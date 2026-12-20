# Identify the active provider

On the PC developer account, run `command -v codebox-rig` before `codebox-rig --check-local-model`. The check belongs to the [account launcher](../../scripts/codebox-pc). A raw development binary has a different CLI.

The launcher normally supplies `openai`, model `coder`, and the local compatible service at `http://127.0.0.1:8080/v1`. Authenticated discovery expects the model alias in the response. An HTTP health response alone is insufficient.

If the selected model differs, check explicit provider, model and endpoint flags, then the presence of environment overrides. Do not print credential values. An existing daemon keeps its session configuration. Check the active process before changing a shell variable.

For service failures, the operator checks `llama-coder.service` and the account-specific key configuration. The development and evaluator accounts use separate credentials. Never copy either key between accounts. Endpoint access grants no evaluation budget.

CLI sign-ins belong to the host running the CLI. A Luna request issued by the Mac evaluation host does not imply the same CLI is installed on the PC.

[Provider routing](providers.md), [Operations](README.md)
