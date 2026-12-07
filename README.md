# RepoMan

RepoMan is a native Windows desktop client for local Git repositories and SVN working copies. A workspace can contain both. A repository can belong to several workspaces.

## Run

Install the Git and Subversion command-line clients you use and make them available on your PATH. To build from source, use Rust 1.87 or later with the Windows MSVC toolchain and Windows SDK.

~~~powershell
cargo run --release
~~~

The standalone executable is **target\release\repoman.exe**. Workspace membership, the last selected repository, and SSH key paths are saved in **%APPDATA%\RepoMan\workspaces.json**.

## Working copies

Drop a folder from Explorer anywhere on the repository tab strip to open it in the selected workspace. RepoMan finds the Git or SVN root even when you drop a subfolder. Dropping an open repository selects its existing tab. You can also choose **Open repo** (Ctrl+O) and paste or browse to a folder. Use the **Workspace** menu to create or rename a group, and the workspace dropdown to switch groups. Removing a repository from a workspace keeps its files on disk.

- **Git** shows staged and unstaged changes separately. Select one or more rows and use **Stage** or **Unstage**. **Commit staged** commits the current index, including partial staging performed in another tool. **Fetch** contacts the configured remote.
- **SVN** commits the selected versioned paths. Use Ctrl or Shift to select multiple rows. **Add** schedules unversioned paths, and **Mark deleted** schedules missing paths. Add a new directory first to see its unversioned children. Include newly added parents when committing their children.
- **F5** refreshes status. **Ctrl+Enter** commits when the message and selection are ready. Switching repositories keeps message drafts and selections during the session.

**All Commits** opens Git history with graph lanes, branches, remote references, tags, and stashes. Select a reference in the sidebar to browse its history. **All Revisions** opens the SVN log. Select a revision to read its message, inspect **Changes**, or browse the **File Tree** at that revision. Double-click a folder to expand it or a changed path in the summary to open its diff. **Local Changes** returns to the working copy. Drag a pane divider to resize it. Use **Split** or **Unified** to change the diff layout.

The bottom status bar names running jobs across workspaces. Click it for full activity and error details. You can browse files during a refresh or diff read. A commit, fetch, or staging operation locks the affected repository pane until the command finishes. You can switch repositories throughout.

Workspace settings save in the background. If a save fails, your changes stay in memory. Choose **Workspace → Retry workspace settings** to save them again. Closing RepoMan waits for pending writes while the window continues to respond.

## SSH keys

Open **SSH keys** and choose **Global**, **Workspace**, or **Repository**. Browse for existing private key files or paste one absolute path per line. Enter them in the order you want to pass them to OpenSSH.

RepoMan uses the first nonempty list in the following order.

1. The repository, wherever it is opened.
2. The active workspace.
3. Global settings.

Clear a list to inherit. With all three lists empty, each client uses its own SSH configuration. With keys selected, Git SSH remotes and SVN's standard **svn+ssh** tunnel use OpenSSH in batch mode. Trust the server using OpenSSH first and load passphrase-protected keys into an agent. RepoMan stores key paths and leaves private key contents in their original files.

## Project layout

- **src/vcs/** contains the provider interface, provider discovery, and the Git and SVN adapters.
- **src/settings.rs** owns workspace persistence and identity resolution.
- **src/ui/desktop.rs** handles navigation, background operations, and repository view state. Each repository has its own operation state. A diff result is matched to its repository and status generation before display.
- **src/ui/windows/** and **src/ui/windows.rc** wrap the Win32 controls and dialogs. The changes list requests visible rows on demand. A future desktop backend can reuse the controller, settings, and providers.
