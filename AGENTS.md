# RepoMan contributor instructions

## Windows and Linux parity

- Windows is the reference for features and behavior. Apply this preference automatically without asking again. Check both desktops when adding, changing, or fixing a feature.
- Match menus, toolbar and context actions, shortcuts, selection, dialogs, confirmations, settings, busy indicators, error recovery, and background operations. Check disabled states and alternate entry points as well as the normal workflow.
- Keep command definitions, validation, state transitions, and repository operations shared. Limit platform code to native widgets, rendering, input, event delivery, and OS integrations. Prefer an existing shared implementation over a second implementation or a source inclusion workaround.
- Cover shared rules with Rust tests and user-visible changes with regression tests for both desktops. Run the Linux smoke suite and the Windows UI suite on their respective platforms. Report missing coverage and runtime checks separately from successful builds and cross-compilation.

## UI responsiveness

- Nothing may block the UI thread. Run repository discovery, Git and SVN commands, filesystem and network access, settings persistence, and expensive history or diff processing on background workers.
- Keep event handlers short. Dispatch work, return to the event loop, and apply results when workers report back. Never wait on the UI thread for a process, a worker, a blocking receive, or a lock held during slow work. Render large results in bounded batches or request visible rows on demand.
- Track busy state per repository. During an exclusive operation such as a commit, disable the affected repository pane and guard the same actions through menus and keyboard shortcuts. Keep the workspace selector, repository tabs, and other repositories usable. Allow browsing during reads when it is safe.
- Capture the destination workspace and repository when an operation starts. Apply its result there even if the user switches tabs. A late diff or history result must never replace a newer selection. Restore the affected controls on both success and failure.
- Keep a status bar visible at the bottom of the window. Show what RepoMan is doing and which repository it is working on, including work continuing in another tab or workspace. Show errors when work fails and a clear ready state when idle.
- When verifying a background operation, try switching workspaces or repositories while it is still running. Check that the window responds, the status bar reports progress, and conflicting actions stay disabled for the correct repository.

## Working with the user

- Use English unless the user asks in another language.
- Before answering, tell the user what you need to know and point out any assumptions you would otherwise make. Wait for their answer before taking action. You may read code in the workspace while waiting.
- Always assume the user has changed files since you last worked on them. Read the current versions.
- Ask before reading code outside the workspace.
- Whenever you take a screenshot, show it to the user as well.
- Think outside the box. Unconventional ideas are welcome.

## Code and design

- Use self-documenting code with descriptive function, class, and variable names. Reserve short names such as `i`, `j`, and `k` for loop indices.
- Use comments only for things the code cannot express, such as a non-obvious invariant or a fix someone might otherwise undo. Improve a name when that would explain the code. Put change history and rationale in the commit message.
- Prefer the project's internal containers when available. Use `std::` containers where the code already uses them. Where practical, reuse container storage on a struct, thread, or job worker to avoid repeated local allocations.
- Keep the design simple and object-oriented programming to a minimum. Prefer data-driven code.
- Use braces for every `if`, `else`, `for`, and `while` body, including single-line bodies. Put `else` on its own line after the closing brace.
- Find the implicit state machines in the app. Choose transitions that improve the experience for users, developers, and agents while preserving existing behavior.

## Verification and workspace hygiene

- Build Beef code with `beefbuild` before reporting it complete.
- For C or C++, check for a workspace `.clang-format` and format changed files after editing. On Windows, try `C:\Program Files\Microsoft Visual Studio\2022\Professional\VC\Tools\Llvm\x64\bin\clang-format.exe`.
- Whenever practical, write a small Python, C, C++, or other suitable script to verify the logic, for example when checking polygons or meshes.
- UI tests live in `tests/ui` and run with `py -3 tests/ui/run.py [names]`. They run on a hidden desktop so they don't take over the screen; set `REPOMAN_VISIBLE_TESTS=1` to watch them. Drag-and-drop tests need real input and always run visibly. Add or update a test there when a change affects behavior. One-off scratch scripts stay in `.temp` and are never committed.
- As a general rule, ignore directories whose names start with `_` or `.`.
- Use the workspace-local `.temp` directory for temporary files. Do not use `%TEMP%`. Periodically check free disk space and clean up old files you created and no longer need.

## Commits and pull requests

- Use natural English for Git, SVN, and other commit messages. Avoid stock AI wording such as “harded” or “infer.”
- Use short lines in the style `NEW: This and that`, `UPDATE: API version`, or `FIX: Missing thing in the thing`. Use multiple short lines when a change needs more detail.
- Omit `Co-Authored-By`, `Claude-Session`, and all other tool attribution from commits and pull request descriptions.
