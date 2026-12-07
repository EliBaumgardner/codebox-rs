"""Records the private parity fixtures: TreeJev's own results on a project's trees and CodeBox tree-eval's
on its labelled studies. They hold the project's trees and prompts, so they stay out of the repository.

    python3 record_private.py --project <project root> [--out <fixtures>/private] [--study <study folder>]

Needs `treejev` and `tree-eval` on PATH. The project's trees are read from `tooling/treejev/trees` and
its probe sets from `tooling/treejev/research/<set>/probes.tsv`.
"""

import argparse
import glob
import hashlib
import json
import os
import shutil
import subprocess

PROBE_TREE = {'breadth': 'sequence_tree_turn', 'research_need': 'research_need', 'rules_need': 'rules_need',
              'sensitive_area': 'sequence_tree_change'}
EVAL_TREES = {'rules_need': 'rules_need', 'research_need': 'research_need', 'breadth': 'sequence_tree_turn'}


def probes(project, folder):
    """Yields (label, state) for each row of a probe set; rules_need puts the label last."""
    path = f'{project}/tooling/treejev/research/{folder}/probes.tsv'
    if not os.path.exists(path):
        return
    for line in open(path, encoding='utf-8'):
        parts = line.rstrip('\n').split('\t')
        if len(parts) < 2 or parts[0] in ('prompt', 'label'):
            continue
        if folder == 'rules_need':
            yield parts[2] if len(parts) > 2 else '', {'prompt': parts[0], 'previousMessage': parts[1]}
        else:
            yield parts[0], {'prompt': parts[1], 'previousMessage': parts[2] if len(parts) > 2 else ''}


def treejev_run(project, tree, state, units=None):
    """Runs one tree through TreeJev in mock mode and returns the case the parity test replays."""
    cmd = ['treejev', 'run', tree, '--mock'] + (['--units', json.dumps(units)] if units is not None else ['--json'])
    p = subprocess.run(cmd + ['--state', json.dumps(state)], cwd=project, capture_output=True, text=True, timeout=60)
    text = p.stdout.strip()
    if units is not None:
        head, _, body = text.partition('\n')
        expected = json.loads(body) if body else None
        if expected:
            expected.pop('executionTimeMs', None)
        return {'tree': tree, 'kind': 'units', 'state': state, 'units': units, 'header': head, 'expected': expected, 'exit': p.returncode}
    return {'tree': tree, 'kind': 'single', 'state': state, 'expected': json.loads(text) if text.startswith('{') else None,
            'stderr': p.stderr.strip()[-300:] if p.returncode else '', 'exit': p.returncode}


def branch_states(graph):
    """One state per local-match and field-choice branch, so every branch the tree can take is run."""
    base = dict(graph.get('globalState') or {})
    states = [dict(base)]
    for node in graph['nodes'].values():
        config = node['config']
        if config['kind'] == 'noul' and config.get('match'):
            field, prefix = config['match']['field'], config['match']['prefix']
            hit = True if prefix == 'yes' else False if prefix == 'no' else prefix + ' rest'
            states += [{**base, field: hit}, {**base, field: 'zzz-no-match'}]
        if config['kind'] == 'choice' and config.get('field'):
            states += [{**base, config['field']: option['id']} for option in config['options']]
    unique = {}
    for state in states:
        unique.setdefault(json.dumps(state, sort_keys=True), state)
    return list(unique.values())


def unit_cases(graph, state):
    """Two valid units, a duplicate id and an empty id, for a tree with a unit spec."""
    units = []
    for index, value in enumerate(['first value', 'second value with more words in it']):
        unit = {'id': f'u{index}'}
        for field in graph['unitSpec']['fields']:
            unit[field['name']] = state[field['name']] if isinstance(state.get(field['name']), str) else value
        units.append(unit)
    return units + [{'id': 'u0'}, {'id': ''}]


def record_tree_parity(project, out):
    """Writes tree_parity/trees (the project's trees) and tree_parity/cases.jsonl (TreeJev's results)."""
    folder = f'{out}/tree_parity'
    shutil.rmtree(folder, ignore_errors=True)
    shutil.copytree(f'{project}/tooling/treejev/trees', f'{folder}/trees')
    with open(f'{folder}/cases.jsonl', 'w', encoding='utf-8') as cases:
        for path in sorted(glob.glob(f'{folder}/trees/*.json')):
            tree = os.path.basename(path)[:-5]
            graph = json.load(open(path, encoding='utf-8'))
            for state in branch_states(graph):
                units = unit_cases(graph, state) if graph.get('unitSpec') else None
                cases.write(json.dumps(treejev_run(project, tree, state, units)) + '\n')
        for folder_name, tree in PROBE_TREE.items():
            graph = json.load(open(f'{folder}/trees/{tree}.json', encoding='utf-8'))
            for _, state in probes(project, folder_name):
                cases.write(json.dumps(treejev_run(project, tree, {**(graph.get('globalState') or {}), **state})) + '\n')


def record_tree_eval(project, out, study):
    """Writes tree_eval/: tree-eval split on a labelled study, and tree-eval run over the probe sets in a mock project."""
    folder = f'{out}/tree_eval'
    shutil.rmtree(folder, ignore_errors=True)
    os.makedirs(f'{folder}/split')
    os.makedirs(f'{folder}/run')
    expected = {'split': [], 'run': []}
    if study:
        shutil.copy(f'{study}/labelled.jsonl', f'{folder}/split/labelled.jsonl')
        for seed, fraction in [(7, 0.4), (3, 0.25)]:
            name = f'labelled.jsonl.{seed}.{fraction}.out'
            subprocess.run(['tree-eval', 'split', '--dataset', f'{folder}/split/labelled.jsonl', '--out', f'{folder}/split/{name}',
                            '--seed', str(seed), '--test-fraction', str(fraction)], check=True)
            expected['split'].append({'dataset': 'labelled.jsonl', 'seed': seed, 'fraction': fraction, 'expected': name})
    work = f'{out}/.tree_eval_work'
    shutil.rmtree(work, ignore_errors=True)
    root = f'{work}/root'
    shutil.copytree(f'{project}/tooling/treejev/trees', f'{root}/tooling/treejev/trees')
    json.dump({'evaluationMode': 'mock'}, open(f'{root}/.treejev.json', 'w'))
    expected['tree_hash'] = hashlib.sha256(b''.join(
        name.encode() + open(f'{root}/tooling/treejev/trees/{name}', 'rb').read()
        for name in sorted(os.listdir(f'{root}/tooling/treejev/trees')) if name.endswith('.json'))).hexdigest()
    for folder_name, tree in EVAL_TREES.items():
        dataset = f'{work}/run-{tree}.jsonl'
        with open(dataset, 'w', encoding='utf-8') as handle:
            for index, (label, state) in enumerate(probes(project, folder_name)):
                handle.write(json.dumps({'id': f'{folder_name}-{index:02d}', 'label': label, 'state': state}) + '\n')
        split = f'{folder}/run/run-{tree}.jsonl.split'
        subprocess.run(['tree-eval', 'split', '--dataset', dataset, '--out', split, '--seed', '7', '--test-fraction', '0.4'], check=True)
        runs_out, cache = f'{work}/out-{tree}', f'{work}/cache-{tree}'
        entry = {'tree': tree, 'dataset': os.path.basename(split), 'calls': []}
        for split_name, flags in [('dev', []), ('test', []), ('test', ['--final']), ('test', ['--final']), ('test', ['--final', '--allow-retest'])]:
            p = subprocess.run(['tree-eval', 'run', '--dataset', split, '--tree', tree, '--root', root, '--split', split_name,
                                '--out', runs_out, '--cache', cache, '--note', 'fixture\tnote'] + flags, capture_output=True, text=True)
            entry['calls'].append({'split': split_name, 'flags': flags, 'code': p.returncode, 'stdout': p.stdout, 'stderr': p.stderr})
        entry['runs'] = [{name: open(f'{runs_out}/runs/{run}/{name}', encoding='utf-8').read() for name in ['results.jsonl', 'score.json', 'report.md']}
                         for run in sorted(os.listdir(f'{runs_out}/runs'))]
        entry['runs_tsv'] = [line.split('\t') for line in open(f'{runs_out}/runs.tsv', encoding='utf-8').read().splitlines()]
        entry['ledger'] = [line.split('\t') for line in open(f'{runs_out}/test-ledger.tsv', encoding='utf-8').read().splitlines()]
        entry['cache'] = {name: json.load(open(f'{cache}/{name}')) for name in sorted(os.listdir(cache))}
        expected['run'].append(entry)
    json.dump(expected, open(f'{folder}/expected.json', 'w', encoding='utf-8'), indent=1, ensure_ascii=False)
    shutil.rmtree(work, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--project', required=True)
    parser.add_argument('--out', default=os.path.join(os.path.dirname(os.path.abspath(__file__)), 'private'))
    parser.add_argument('--study', help='a labelled study folder holding labelled.jsonl, e.g. tooling/treejev/research/delegate_select')
    args = parser.parse_args()
    project = os.path.abspath(args.project)
    os.makedirs(args.out, exist_ok=True)
    record_tree_parity(project, args.out)
    record_tree_eval(project, args.out, args.study and os.path.abspath(os.path.join(project, args.study)))


if __name__ == '__main__':
    main()
