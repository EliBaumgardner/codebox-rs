# Which executable and evaluator ran?

Compare identities before relying on an earlier measurement. A Git revision identifies tracked source. It cannot identify a previously built executable or the settings an existing process loaded.

**On the Mac**, inspect the operator pointer and matching controller path.

```sh
base="$HOME/.local/share/codebox-luna/production"
readlink "$base"
cat "$base/controller-path"
(cd "$base" && shasum -a 256 -c operator.sha256)
```

**On the PC developer account**, inspect the working copy and desktop binary.

```sh
cd ~/src/codebox-rs
git status --short --branch
git rev-parse HEAD
sha256sum target/release/codebox-rig
(cd eval-train && python3 -B -m promotion.install status)
```

A managed identity error is a stop for the signed path. Do not relabel the desktop executable or overwrite it to clear the error. Compare with [recorded identities](../../project/state.md#what-runs).

**On the evaluator**, use the approved controller copy. Check the operator's file manifest there as well, then compare the frozen plan's binary, host, worker image and policy. No model call is needed to inspect those files.

[Bench identities](installation.md), [Promotion](promotion.md), [Operations](README.md)
