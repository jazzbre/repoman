# repoman

repoman is a desktop client for local Git repositories and SVN working copies. It has native Windows and macOS interfaces and an experimental GTK4 interface for Linux. A workspace can contain both repository types. A repository can belong to several workspaces.

repoman checks Git or SVN when it opens or refreshes a repository. If the client is missing, install the suggested command-line tools and choose **Retry** for a saved repository or open the folder again. Restart repoman if the installer changed your PATH. Git LFS is checked for repositories that declare an LFS filter in the root `.gitattributes`. SSH guidance appears when a command cannot start SSH. repoman does not install tools.

## Run on macOS

Unzip **repoman-0.2.0-macos-universal.zip** and open **repoman.app** on macOS 12 or later. The download is ad hoc signed and has not been notarized by Apple, so macOS may block the first launch. The universal build runs on Intel and Apple Silicon. Install the command-line clients you use. Apple's Command Line Tools include Git. Homebrew users can install Subversion with `brew install subversion` and Git LFS with `brew install git-lfs` followed by `git lfs install`.

Choose **Workspace → Open Repository** (⌘O), drop folders on the window, or use **Add from URL**. Switch repositories with Control-Tab and Control-Shift-Tab. Use ⌘1 for local changes, ⌘2 for history, and ⌘3 through ⌘5 for the history inspector. ⌘F focuses search, ⌘R refreshes, and ⌘⇧H jumps to HEAD. Select changed lines or hover over a changed block to stage, unstage or discard it. F7 and Shift-F7 move between conflicts. Use ⌘Return to commit and ⌘⌥Return to commit and push. Click the status bar to see activity across repositories.

Choose **Dark**, **Light**, or **Repo** from **Settings**. The editor, lists, and diff viewer use the same palettes as Windows. Settings and session data live in `~/Library/Application Support/RepoMan`. Configured SSH keys use OpenSSH. **Remember in Keychain** stores a passphrase in the login keychain. Use **SSH Keys → Forget Passphrase** to remove it.

### Build and test on macOS

Use Rust 1.87 or later and Xcode with the macOS SDK and Swift compiler. For a development build, run `cargo run --locked`. To package both architectures, run

~~~sh
rustup target add x86_64-apple-darwin aarch64-apple-darwin
bash packaging/macos.sh
open target/repoman.app
~~~

The packaging script gives the bundle an ad hoc signature for local use. Distribution with a Developer ID and notarization is a separate step.

Run `cargo test --locked` for Rust tests. With Git, SVN, svnadmin and Python 3 installed, run `python3 tests/ui/macos_smoke.py` from a logged-in Mac desktop. It builds a test version, opens an AppKit window and exercises temporary repositories under `.temp`. The UI test driver is excluded from release builds.

## Run on Linux

On Ubuntu 24.04 amd64, open the release package in App Center or run `sudo apt install ./repoman_0.2.0_amd64.deb` in its download directory. Launch **repoman** from the applications menu or run `repoman`.

To build from source with Rust 1.87 or later, run

~~~sh
sudo apt install build-essential pkg-config libgtk-4-dev git subversion openssh-client libsecret-tools
cargo build --locked --release
./target/release/repoman
~~~

To build the installer, install `fakeroot dpkg-dev ffmpeg desktop-file-utils` and run `bash packaging/ubuntu.sh`. The package goes in the Cargo target directory.

Drop local directories on the repository tab strip or pass them on the command line. repoman offers to create a Git repository in a folder that doesn't have one. **Local changes** supports Git staging, SVN additions and commits. The preview switches between side-by-side and unified diffs. Both mark the words that changed within a line. **All commits** shows the graph and the **Commit**, **Changes** and **File Tree** tabs. Click a branch to browse it. Right-click a branch, tag, stash, remote, worktree, submodule, file or commit for actions on that item. Right-click a sidebar heading to add an item. Use Ctrl or Shift to select multiple files or commits. Right-click changed lines in either diff layout to stage, unstage or discard a block or selection. In a conflicted file, right-click a conflict to choose one side or both, then mark the file resolved. Git Pull merges or rebases a remote branch into the current branch. Push publishes a new branch or updates its upstream.

Use **Workspace → Add from URL** to clone a Git repository or check out an SVN working copy. **Depth** limits how many Git commits or how much of the SVN tree to download. The dialog keeps your last provider, depth and parent folder until repoman closes. The **File list** menu controls grouping, sorting and visibility. The **History** menu controls references, first-parent traversal and the commit search range. **Settings → Single commit message box** switches editor layouts and keeps your draft.

Use **Amend** to edit the last Git commit. Turn it off to restore your draft. **Commit and Push** pushes once, and **Push after commit** saves that preference. Open **Reflog** to browse earlier branch positions. File, reference and commit searches support regular expressions and recent searches.

Click the status bar or choose **Repository → Activity log…** to see the current status and the last 300 Git and SVN commands, newest first. You can keep working while the report is open. Close and reopen it for a fresh snapshot.

**Settings** offers Dark, Light and Repo colors with separate interface and diff fonts. repoman restores window size, maximized state, pane dividers, active workspace, repository and selections on a normal exit. The desktop compositor controls window placement.

Linux uses the same [keyboard shortcuts](#keyboard-shortcuts) as Windows.

**SSH keys** accepts absolute private key paths, one per line. A repository list overrides its workspace list, which overrides the global list. Clear a list to inherit. With no configured keys, Git and SVN use their normal authentication. For configured keys, OpenSSH can use an agent or ask repoman to unlock the key. Check **Remember in desktop keyring** to save the passphrase through Secret Service (for example GNOME Keyring). To clear it, place the cursor on the key path and select **Forget passphrase for current line**. Settings live in `$XDG_CONFIG_HOME/repoman`, usually `~/.config/repoman`. The JSON files store key paths only.

Under WSL, repoman defaults to Cairo software rendering to avoid WSLg graphics driver issues. Set `GSK_RENDERER` to override it. Native Linux uses GTK's default renderer.

WSL runs Linux Git with its own configuration. If Windows and Linux report different changes for the same checkout, compare `git config --get core.autocrlf` in both environments before staging files. For a Windows checkout that uses `core.autocrlf=true`, try `GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.autocrlf GIT_CONFIG_VALUE_0=true ./target/release/repoman` in WSL to match that setting for one run.

To run the Linux UI smoke test, install `xvfb xauth xdotool dbus-daemon python3-pyatspi ffmpeg` and run

~~~sh
xvfb-run -a dbus-run-session -- /usr/bin/python3 tests/ui/linux_smoke.py target/release/repoman
~~~

To check file row colors against KDE’s light GTK theme, install `breeze-gtk-theme` and prefix the command with `GTK_THEME=Breeze`.

To check diff text at 125% Wayland scaling, install `sway grim fonts-dejavu-core` and run the test on its own headless display.

~~~sh
dbus-run-session -- /usr/bin/python3 tests/ui/linux_diff_font.py target/release/repoman
~~~

The remaining sections describe the Windows client.

## Run on Windows

Install the Git and Subversion command-line clients you use and make them available on your PATH. To build from source, use Rust 1.87 or later with the Windows MSVC toolchain and Windows SDK.

~~~powershell
cargo run --release
~~~

The standalone executable is **target\release\repoman.exe**. repoman saves workspace membership and SSH key paths in **%APPDATA%\RepoMan\workspaces.json**. Beside it, **session.json** remembers the last workspace, the selected repository in each workspace, the window's normal position and size, its maximized state, and all four pane dividers. Existing selections carry over on the first launch after upgrading. If a monitor is disconnected, repoman brings the window back onto an available display.

## Settings

The **Settings** menu (Ctrl+,) holds what applies to every workspace. It switches between **Dark** (the default), **Light**, and **Repo** (navy and blue). Choose **Interface font and size** for menus, controls, and history, or **Diff font and size** for code in both split and unified views. These choices apply immediately and are saved for all workspaces in **workspaces.json**.

## Working copies

Choose **Workspace → Add from URL** to clone a Git repository or check out an SVN working copy. Enter the URL, choose a parent folder, and edit the suggested new folder name if needed. **Depth** limits how many Git commits or how much of the SVN tree to download. Leave it empty or on **Full** for everything. The dialog keeps your last provider, depth and parent folder until repoman closes. The download uses that workspace’s SSH keys with the global keys as a fallback. You can keep working in other tabs. When the download finishes, the new repository opens in the workspace where you started it. If a download fails partway, repoman keeps any files that are left and shows where they are. Git clones can contain files whose full path is longer than 260 characters. repoman saves `core.longpaths=true` in each new clone so other Git tools can read those files too, and leaves your global Git settings alone. The Recycle Bin can't hold files with such long paths, and Windows would delete them permanently, so repoman keeps them when you delete or clean files.

Drop a folder from Explorer anywhere on the repository tab strip to open it in the selected workspace. repoman finds the Git or SVN root even when you drop a subfolder. Dropping an open repository selects its existing tab. You can also choose **Open repo** (Ctrl+O) and paste or browse to a folder. If the folder isn't in a repository yet, repoman offers to create a Git repository there. Use the **Workspace** menu to create or rename a group, and the workspace dropdown to switch groups. Removing a repository from a workspace keeps its files on disk.

- **Git** shows staged and unstaged changes separately. Select one or more rows and use **Stage** or **Unstage**, or **Stage All** and **Unstage All** in the **Repository** menu and the right-click menu of **Local Changes**. Stage All skips untracked files while they are hidden. **Commit staged** commits the current index, including partial staging performed in another tool. On the toolbar, **Fetch** downloads the changes of every remote. **Pull** merges or rebases a remote branch into the checked-out branch. **Push** sends that branch to its upstream, or publishes a new branch to the remote and name you choose. **New Branch** starts from the checked-out branch, or from the current commit on a detached HEAD, which is where submodules usually are. Right-click a submodule in the sidebar to update, sync, edit or remove it. **Update** checks out the commit your repository records. repoman also does this for you when you switch branches, check out a commit or tag, pull, fast-forward or merge, and downloads submodules that are new on that branch. It leaves a submodule alone if it had changes or wasn't on the recorded commit, and says so in the status bar. **Update to Latest Commit** moves to the newest commit of the branch the submodule follows and leaves the new version for you to commit. **Edit URL and Branch** changes where it comes from and which branch it follows. Commit **.gitmodules** afterwards to share the change. repoman won't remove a submodule that has changes or commits you haven't recorded.
- **SVN** commits the selected versioned paths. Use Ctrl or Shift to select multiple rows. **Add** schedules unversioned paths, and **Mark deleted** schedules missing paths. Add a new directory first to see its unversioned children. Include newly added parents when committing their children. **Update** brings the whole working copy up to date and leaves any conflicts for you to resolve.
- **F5** refreshes status. **Ctrl+Enter** commits when the message and selection are ready. Switching repositories keeps message drafts and selections during the session.

Open **File list options** beside **Stage** or **Add** to switch between a flat list and a folder tree. Sort by path, filename, status, or extension and toggle **Descending** to reverse the order. **Hide Untracked Files** and **Show Ignored Files** work independently. **Ignore Whitespace in Diffs** is in this menu and in the history options. Lines can't be staged from a diff without its whitespace changes, so turn it off to stage part of a file. These preferences apply across workspaces. In the tree, click a folder arrow or use the Left and Right keys to collapse and expand it.

A green **+** marks an untracked path, a blue **A** marks an addition scheduled in SVN or staged in Git, and a red **D** marks a deletion. SVN shows a missing path with **−** until you choose **Mark deleted**.

Right-click a changed file in either view to open it, locate it in Explorer, browse its history, or act on its current status. **Copy Path** (Ctrl+C) and **Copy Full Path** (Ctrl+Shift+C) copy one selected path per line. **Ignore This File** adds a literal rule to the containing directory's `.gitignore` or `svn:ignore`. Git's **Discard Unstaged Changes** restores the selected files from the index. SVN's **Revert Changes** restores the selected working-copy paths. Both show the affected paths for confirmation.

Right-click a Git branch in the sidebar to switch, create a branch at its tip, merge it into the current branch, rename it, delete it with Git's merged-branch check, or copy its name. **Push** sends the selected local branch to its upstream. Right-click a remote branch to check it out as a new local tracking branch or delete it from its remote. Right-click the **Branches** heading to create a branch, push several at once, or clean up old ones.

To change the address of a repository, right-click its name above the sidebar and choose **Edit Remote URL**. It edits the remote of the current branch. Right-click a remote in the sidebar to edit another one. For an SVN working copy the entry is **Edit Repository URL**. Use it when the server has moved.

After an amend, rebase or undo, the remote still has the old commits and an ordinary push is rejected. The **Push** dialog then offers **Force push**. It stops if someone has pushed since your last fetch, so commits you haven't seen are never overwritten.

Right-click the repository name above the sidebar for **Repository Info**, to show the folder in File Explorer, to open a terminal there, or to copy its path. On Linux, set `TERMINAL` to choose the terminal.

**All Commits** opens Git history with graph lanes, branches, remote references, tags, and stashes. Select a reference in the sidebar to browse its history. **All Revisions** opens the SVN log. Select a revision to read its message, inspect **Changes**, or browse the **File Tree** at that revision. Double-click a folder to expand it or a changed path in the summary to open its diff. **Local Changes** returns to the working copy. Drag a pane divider to resize it. Use **Split** or **Unified** to change the diff layout.

A **\*** after the name on a repository's tab means it has local changes. Untracked files count unless **Hide Untracked Files** is on. repoman updates the open tab with every refresh. It checks the other tabs one at a time in the background, at startup and when you return to the window.

The bottom status bar names running jobs across workspaces. Click it for full activity and error details. During **Fetch** or **Refresh**, you can browse commits, files, and diffs while repoman loads updates in the background. The loaded view stays visible if a refresh fails. Fetch locks conflicting actions in that repository. Commits and staging lock the affected repository pane. You can switch repositories throughout.

Workspace settings save in the background. If a save fails, your changes stay in memory. Choose **Settings → Save settings again** to retry. If the settings can't be loaded at startup, use **Recover settings**. Closing repoman waits for pending writes while the window continues to respond.

## Keyboard shortcuts

These work on Windows and Linux.

| Shortcut | Action |
| --- | --- |
| Alt+W / Alt+R / Alt+S / Alt+T | Workspace / Repository / SSH keys / Settings |
| Ctrl+O | Open repository |
| Ctrl+A | Select all changes in the active file group |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous repository |
| F5 or Ctrl+R | Refresh the current repository |
| Ctrl+1 / Ctrl+2 | Local changes / All commits |
| Ctrl+3 / Ctrl+4 / Ctrl+5 | Commit / Changes / File Tree in history |
| Ctrl+F | Focus file or commit search in the current view |
| Ctrl+H | Jump to HEAD in history |
| F7 / Shift+F7 | Next / previous conflict in the preview |
| Ctrl+C / Ctrl+Shift+C in a working file list | Copy relative / full paths |
| Ctrl+V in a working file list | Review and apply a patch from the clipboard |
| Delete in a working file list | Review changes to discard or untracked files to move to the Recycle Bin or Trash |
| Enter in a working file list | Stage, unstage or schedule the selected path |
| Ctrl+Shift+S / Ctrl+Shift+U | Stage all / unstage all Git changes |
| Ctrl+Enter | Commit from Local changes |
| Ctrl+Alt+Enter | Commit and push Git changes |
| Ctrl+, / Ctrl+Q | Settings / Quit |

## SSH keys

Open **SSH keys** and choose **Global**, **Workspace**, or **Repository**. Browse for existing private key files or paste one absolute path per line. Enter them in the order you want to pass them to OpenSSH.

repoman uses the first nonempty list in the following order.

1. The repository, wherever it is opened.
2. The active workspace.
3. Global settings.

Clear a list to inherit. With all three lists empty, each client uses its own SSH configuration. With keys selected, Git SSH remotes and SVN's standard **svn+ssh** tunnel use OpenSSH. An SSH agent can supply an unlocked key.

When you save SSH keys, repoman checks the files and lists any with overly broad permissions. **Fix Permissions** sets the listed files to `0600` on macOS and Linux. On Windows it disables permission inheritance and grants access only to your account. Ownership stays unchanged. **Cancel** returns to the editor without saving. Git and SVN operations never trigger this repair.

When OpenSSH asks whether to trust a new host, repoman shows the host and its SHA256 fingerprint. Compare it with a trusted record from the server administrator. Confirm only if it matches. OpenSSH saves the accepted key in its known hosts file. If a saved key changes, repoman leaves the warning in place.

When OpenSSH requests a selected key’s passphrase, repoman opens an **Unlock SSH key** prompt for that repository. You can switch repositories while it waits. Unlocking remembers the passphrase for this repoman session. Check **Remember this key in Windows Credential Manager** to reuse it after restarting repoman or Windows. Workspaces using the same key share the remembered passphrase.

Choose **SSH keys → Forget passphrase…** to clear repoman’s session copy and its Windows credential for a key. Your key file stays in place. repoman’s JSON settings contain only key paths.

## Project layout

- **src/vcs/** contains the provider interface, provider discovery, and the Git and SVN adapters.
- **src/settings.rs** owns workspace persistence and identity resolution.
- **src/ui/desktop.rs** handles navigation, background operations, and repository view state. Each repository has its own operation state. A diff result is matched to its repository and status generation before display.
- **src/ui/windows/** and **src/ui/windows.rc** wrap the Win32 controls and dialogs. The changes list requests visible rows on demand.
- **src/ui/macos/** contains the Swift AppKit window and Rust platform adapter. The macOS and Windows interfaces share the desktop controller, actions and control identifiers. Cargo generates the Swift identifiers from **src/ui/desktop_controls.rs**.
- **src/ui/linux.rs** and **src/ui/linux/** implement the GTK4 desktop.
