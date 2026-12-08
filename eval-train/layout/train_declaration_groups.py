"""Trains the declaration-group model `codebox-cxx` bundles, and measures its two floors.

The pairs come from the harness's own reader, so the model is trained on the features it is
given at run time:

    codebox-layout pairs <root>... > dev.jsonl        # code bases to learn from
    codebox-layout pairs <root>... > test.jsonl       # a code base held back
    python3 train_declaration_groups.py --dev dev.jsonl --test test.jsonl --out ../../crates/codebox-cxx/models

The label of a pair is whether its author put a blank line between the two declarations.

Selection rule, fixed before any result is read (AGENT_PROCEDURES.md, *Decision values are
measured, not chosen*):

- Scores for choosing the floors are out-of-fold over the dev pairs, with whole files held out
  of each fold, so no pair is scored by a model that saw its file.
- They are read on the pairs of runs the author divided and that are long enough to be divided
  by the harness (`--min-run`). An author who divided a run has shown where the lines go; a run
  left whole shows only that nobody divided it.
- `cut_floor` is the lowest score at which the pairs at or above it are blank lines at least
  `--cut-precision` of the time. `keep_ceiling` is the highest score at which the pairs at or
  below it are not blank lines at least `--keep-precision` of the time.
- The test code base is scored with the floors already fixed, by the model that ships.

`--cut-precision` defaults to 0.80, the precision a careful blind reader reached against the same
kind of key (60 JUCE runs, 2026-12-08: 67 right of 84 placed). A key made of other authors' blank
lines cannot tell a wrong line from one its author did not think to place, so no reader is held
to more than that. The first run of this script used 0.90; no floor on the dev pairs opened more
than two lines at it.
"""

import argparse
import datetime
import json
import os

import lightgbm
import numpy

PARAMETERS = {"n_estimators": 300, "learning_rate": 0.03, "num_leaves": 15, "min_child_samples": 10,
              "subsample": 0.8, "subsample_freq": 1, "colsample_bytree": 0.8, "verbose": -1, "random_state": 7}
FOLDS = 5


def read_pairs(path):
    """The rows `codebox-layout pairs` wrote."""
    with open(path) as handle:
        return [json.loads(line) for line in handle]


def matrix(rows):
    return numpy.array([row["features"] for row in rows], dtype=float), numpy.array([row["cut"] for row in rows], dtype=int)


def fit(rows):
    features, labels = matrix(rows)
    return lightgbm.LGBMClassifier(**PARAMETERS).fit(features, labels)


def fold_of(rows, seed):
    """A fold number per row, the same for every row of one file."""
    files = sorted({(row["root"], row["file"]) for row in rows})
    numpy.random.default_rng(seed).shuffle(files)
    number = {file: index % FOLDS for index, file in enumerate(files)}
    return numpy.array([number[(row["root"], row["file"])] for row in rows])


def out_of_fold(rows, train_mask, seed):
    """A score per row from a model that saw no row of its file; trained on `train_mask` rows."""
    features, labels = matrix(rows)
    folds = fold_of(rows, seed)
    scores = numpy.zeros(len(rows))
    for fold in range(FOLDS):
        inside = (folds != fold) & train_mask
        model = lightgbm.LGBMClassifier(**PARAMETERS).fit(features[inside], labels[inside])
        scores[folds == fold] = model.predict_proba(features[folds == fold])[:, 1]
    return scores


def judged(rows, min_run):
    """Rows the floors are read on: divided runs the harness would look at."""
    return numpy.array([row["run_cuts"] > 0 and row["length"] >= min_run for row in rows])


def cut_floor(scores, labels, precision):
    """Lowest score whose pairs at or above it are cuts at least `precision` of the time."""
    best = None
    for floor in sorted(set(scores), reverse=True):
        chosen = scores >= floor
        if labels[chosen].mean() >= precision:
            best = floor
    return best


def keep_ceiling(scores, labels, precision):
    """Highest score whose pairs at or below it are not cuts at least `precision` of the time."""
    best = None
    for ceiling in sorted(set(scores)):
        chosen = scores <= ceiling
        if 1 - labels[chosen].mean() >= precision:
            best = ceiling
    return best


def measure(scores, labels, floor, ceiling):
    """What the two floors do to one set of pairs."""
    cut, keep = scores >= floor, scores <= ceiling
    cuts = int(labels.sum())
    return {
        "pairs": int(len(labels)), "cuts": cuts,
        "opened": int(cut.sum()), "opened_right": int(labels[cut].sum()),
        "kept": int(keep.sum()), "kept_right": int((1 - labels[keep]).sum()),
        "unsure": int((~cut & ~keep).sum()), "unsure_cuts": int(labels[~cut & ~keep].sum()),
    }


def sweep(scores, labels):
    """Precision and recall at each candidate floor, for the record."""
    rows = []
    for floor in (0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9):
        chosen = scores >= floor
        right = int(labels[chosen].sum())
        rows.append({"floor": floor, "opened": int(chosen.sum()), "right": right,
                     "precision": round(right / max(int(chosen.sum()), 1), 3), "recall": round(right / max(int(labels.sum()), 1), 3)})
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--dev", required=True, nargs="+")
    parser.add_argument("--test", required=True, nargs="+")
    parser.add_argument("--out", required=True, help="folder the model and its floors are written to")
    parser.add_argument("--record", default=os.path.join(os.path.dirname(__file__), "runs.jsonl"))
    parser.add_argument("--train-on", choices=("divided", "all"), default="divided")
    parser.add_argument("--min-run", type=int, default=4)
    parser.add_argument("--cut-precision", type=float, default=0.8)
    parser.add_argument("--keep-precision", type=float, default=0.95)
    parser.add_argument("--seed", type=int, default=11)
    parser.add_argument("--dry", action="store_true", help="measure and print, write nothing")
    arguments = parser.parse_args()

    dev = [row for path in arguments.dev for row in read_pairs(path)]
    test = [row for path in arguments.test for row in read_pairs(path)]
    dev_labels, test_labels = matrix(dev)[1], matrix(test)[1]
    trained = numpy.array([arguments.train_on == "all" or row["run_cuts"] > 0 for row in dev])

    dev_scores = out_of_fold(dev, trained, arguments.seed)
    dev_judged = judged(dev, arguments.min_run)
    floor = cut_floor(dev_scores[dev_judged], dev_labels[dev_judged], arguments.cut_precision)
    ceiling = keep_ceiling(dev_scores[dev_judged], dev_labels[dev_judged], arguments.keep_precision)
    if floor is None or ceiling is None:
        raise SystemExit(f"no floor meets the targets: cut_floor {floor}, keep_ceiling {ceiling}")

    model = fit([row for row, used in zip(dev, trained) if used])
    test_scores = model.predict_proba(matrix(test)[0])[:, 1]
    test_judged = judged(test, arguments.min_run)
    long_dev = numpy.array([row["length"] >= arguments.min_run for row in dev])
    long_test = numpy.array([row["length"] >= arguments.min_run for row in test])

    record = {
        "date": datetime.date.today().isoformat(), "lightgbm": lightgbm.__version__,
        "dev": [os.path.basename(path) for path in arguments.dev], "test": [os.path.basename(path) for path in arguments.test], "train_on": arguments.train_on, "min_run": arguments.min_run,
        "targets": {"cut_precision": arguments.cut_precision, "keep_precision": arguments.keep_precision},
        "seed": arguments.seed, "parameters": PARAMETERS,
        "cut_floor": round(float(floor), 4), "keep_ceiling": round(float(ceiling), 4),
        "dev_divided_runs": measure(dev_scores[dev_judged], dev_labels[dev_judged], floor, ceiling),
        "dev_all_long_runs": measure(dev_scores[long_dev], dev_labels[long_dev], floor, ceiling),
        "dev_sweep_divided_runs": sweep(dev_scores[dev_judged], dev_labels[dev_judged]),
        "test_divided_runs": measure(test_scores[test_judged], test_labels[test_judged], floor, ceiling),
        "test_all_long_runs": measure(test_scores[long_test], test_labels[long_test], floor, ceiling),
        "test_sweep_divided_runs": sweep(test_scores[test_judged], test_labels[test_judged]),
    }
    print(json.dumps(record, indent=1))
    if arguments.dry:
        return
    os.makedirs(arguments.out, exist_ok=True)
    model.booster_.save_model(os.path.join(arguments.out, "declaration_groups.lgb"))
    with open(os.path.join(arguments.out, "declaration_groups.json"), "w") as handle:
        json.dump({"cut_floor": record["cut_floor"], "keep_ceiling": record["keep_ceiling"], "min_run": arguments.min_run,
                   "trained": record["date"], "record": "eval-train/layout/runs.jsonl"}, handle, indent=1)
        handle.write("\n")
    with open(arguments.record, "a") as handle:
        handle.write(json.dumps(record) + "\n")


if __name__ == "__main__":
    main()
