# RepoMan

RepoMan is a native Windows desktop client for local Git repositories and SVN working copies. A workspace can contain both. A repository can belong to several workspaces.

## Run

Install the Git and Subversion command-line clients you use and make them available on your PATH. To build from source, use Rust 1.87 or later with the Windows MSVC toolchain and Windows SDK.

~~~powershell
cargo run --release
~~~

The standalone executable is **target\release\repoman.exe**. RepoMan saves workspace membership and SSH key paths in **%APPDATA%\RepoMan\workspaces.json**. Beside it, **session.json** remembers the last workspace, the selected repository in each workspace, the window's normal position and size, its maximized state, and all four pane dividers. Existing selections carry over on the first launch after upgrading. If a monitor is disconnected, RepoMan brings the window back onto an available display.

## Appearance

The **Appearance** menu switches between **Dark** (the default), **Light**, and **Repo** (navy and blue). Choose **Interface font and size** for menus, controls, and history, or **Diff font and size** for code in both split and unified views. These choices apply immediately and are saved for all workspaces in **workspaces.json**.

## Working copies

Choose **Workspace → Add from URL** to clone a Git repository or check out an SVN working copy. Enter the URL, choose a parent folder, and edit the suggested new folder name if needed. The download uses that workspace’s SSH keys with the global keys as a fallback. You can keep working in other tabs. When the download finishes, the new repository opens in the workspace where you started it.

Drop a folder from Explorer anywhere on the repository tab strip to open it in the selected workspace. RepoMan finds the Git or SVN root even when you drop a subfolder. Dropping an open repository selects its existing tab. You can also choose **Open repo** (Ctrl+O) and paste or browse to a folder. Use the **Workspace** menu to create or rename a group, and the workspace dropdown to switch groups. Removing a repository from a workspace keeps its files on disk.

- **Git** shows staged and unstaged changes separately. Select one or more rows and use **Stage** or **Unstage**. **Commit staged** commits the current index, including partial staging performed in another tool. On the toolbar, **Fetch** downloads remote changes. **Pull** fast-forwards the checked-out branch from its configured upstream, and **Push** publishes that branch to the same upstream. Both show the source and destination for confirmation.
- **SVN** commits the selected versioned paths. Use Ctrl or Shift to select multiple rows. **Add** schedules unversioned paths, and **Mark deleted** schedules missing paths. Add a new directory first to see its unversioned children. Include newly added parents when committing their children. **Update** brings the whole working copy up to date and leaves any conflicts for you to resolve.
- **F5** refreshes status. **Ctrl+Enter** commits when the message and selection are ready. Switching repositories keeps message drafts and selections during the session.

Open **File list options** beside **Stage** or **Add** to switch between a flat list and a folder tree. Sort by path, filename, status, or extension and toggle **Descending** to reverse the order. **Hide Untracked Files** and **Show Ignored Files** work independently. These preferences apply across workspaces. In the tree, click a folder arrow or use the Left and Right keys to collapse and expand it.

A green **+** marks an untracked path, a blue **A** marks an addition scheduled in SVN or staged in Git, and a red **D** marks a deletion. SVN shows a missing path with **−** until you choose **Mark deleted**.

Right-click a changed file in either view to open it, locate it in Explorer, browse its history, or act on its current status. **Copy Path** (Ctrl+C) and **Copy Full Path** (Ctrl+Shift+C) copy one selected path per line. **Ignore This File** adds a literal rule to the containing directory's `.gitignore` or `svn:ignore`. Git's **Discard Unstaged Changes** restores the selected files from the index. SVN's **Revert Changes** restores the selected working-copy paths. Both show the affected paths for confirmation.

Right-click a Git branch in the sidebar to switch, create a branch at its tip, merge it into the current branch, rename it, delete it with Git's merged-branch check, or copy its name. **Pull** fast-forwards the current branch from its upstream. **Push** sends the selected local branch to its configured upstream. Right-click a remote branch to check it out as a new local tracking branch.

**All Commits** opens Git history with graph lanes, branches, remote references, tags, and stashes. Select a reference in the sidebar to browse its history. **All Revisions** opens the SVN log. Select a revision to read its message, inspect **Changes**, or browse the **File Tree** at that revision. Double-click a folder to expand it or a changed path in the summary to open its diff. **Local Changes** returns to the working copy. Drag a pane divider to resize it. Use **Split** or **Unified** to change the diff layout.

The bottom status bar names running jobs across workspaces. Click it for full activity and error details. During **Fetch** or **Refresh**, you can browse commits, files, and diffs while RepoMan loads updates in the background. The loaded view stays visible if a refresh fails. Fetch locks conflicting actions in that repository. Commits and staging lock the affected repository pane. You can switch repositories throughout.

Workspace settings save in the background. If a save fails, your changes stay in memory. Choose **Workspace → Retry workspace settings** to save them again. Closing RepoMan waits for pending writes while the window continues to respond.

## SSH keys

Open **SSH keys** and choose **Global**, **Workspace**, or **Repository**. Browse for existing private key files or paste one absolute path per line. Enter them in the order you want to pass them to OpenSSH.

RepoMan uses the first nonempty list in the following order.

1. The repository, wherever it is opened.
2. The active workspace.
3. Global settings.

Clear a list to inherit. With all three lists empty, each client uses its own SSH configuration. With keys selected, Git SSH remotes and SVN's standard **svn+ssh** tunnel use OpenSSH. Trust the server with OpenSSH before connecting. An SSH agent can supply an unlocked key.

When OpenSSH requests a selected key’s passphrase, RepoMan opens an **Unlock SSH key** prompt for that repository. You can switch repositories while it waits. Unlocking remembers the passphrase for this RepoMan session. Check **Remember this key in Windows Credential Manager** to reuse it after restarting RepoMan or Windows. Workspaces using the same key share the remembered passphrase.

Choose **SSH keys → Forget passphrase…** to clear RepoMan’s session copy and its Windows credential for a key. Your key file stays in place. RepoMan’s JSON settings contain only key paths.

## Project layout

- **src/vcs/** contains the provider interface, provider discovery, and the Git and SVN adapters.
- **src/settings.rs** owns workspace persistence and identity resolution.
- **src/ui/desktop.rs** handles navigation, background operations, and repository view state. Each repository has its own operation state. A diff result is matched to its repository and status generation before display.
- **src/ui/windows/** and **src/ui/windows.rc** wrap the Win32 controls and dialogs. The changes list requests visible rows on demand. A future desktop backend can reuse the controller, settings, and providers.
