# Operating the development PC from a Mac

## Daily use

Choose the interface by the work you want to do. Confirm the destination before editing. The primary checkout is `codebox@llm-server:~/src/codebox-rs`. Keep the Mac recovery copy separate.

| Mac entry point | Purpose |
|---|---|
| `codebox-remote status` | Inspect PC account, project, build and authenticated model discovery. |
| `codebox-remote codebox-rs` | Open or resume a project shell on the PC. Check `pwd` and `git status -sb`. |
| `codebox-rig --mode readonly` | Use the configured launcher to inspect the project. Verify the selected host and model. |
| `codebox-neon` | Use the desktop bridge. Keep the display available for window operations. See [bridge setup](BRIDGE_NEON_PROMPT.md). |

The Mac client and PC daemon can have different builds. Check [identities](operations/identity.md) before comparing behavior. The installed PC launcher points at the release executable. **`codebox-remote build` invokes a release build.** Use [development verification](operations/verify.md) for work that must leave it untouched.

## Troubleshooting

- [Remote connection and tmux](operations/connect.md)
- [Provider and account checks](operations/access.md)
- [Session recovery after interruption](operations/session-recovery.md)
- [Checkout recovery without overwriting work](operations/checkout.md)
- [Release recovery](../eval-train/current/release-recovery.md)

The developer owns the checkout and worker-facing code. The separate evaluator owns protected panels, run reservations, grading and signing. A remote shell connection does not grant access to evaluator data.
