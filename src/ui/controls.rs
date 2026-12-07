pub const WORKSPACE: i32 = 101;
pub const REPOSITORIES: i32 = 102;
pub const ADD_REPO: i32 = 103;
pub const TITLE: i32 = 104;
pub const LOCATION: i32 = 105;
pub const REFRESH: i32 = 106;
pub const FETCH: i32 = 107;
pub const CHANGES_LABEL: i32 = 108;
pub const CHANGES: i32 = 109;
pub const PREPARE: i32 = 110;
pub const UNSTAGE: i32 = 111;
pub const DIFF_LABEL: i32 = 112;
pub const DIFF: i32 = 113;
pub const MESSAGE: i32 = 115;
pub const COMMIT: i32 = 116;
pub const STATUS: i32 = 117;
pub const NEW_WORKSPACE: i32 = 201;
pub const RENAME_WORKSPACE: i32 = 202;
pub const REMOVE_WORKSPACE: i32 = 203;
pub const EXIT: i32 = 204;
pub const OPEN_REPOSITORY: i32 = 205;
pub const REMOVE_REPOSITORY: i32 = 206;
pub const MENU_REFRESH: i32 = 207;
pub const GLOBAL_KEYS: i32 = 208;
pub const WORKSPACE_KEYS: i32 = 209;
pub const REPOSITORY_KEYS: i32 = 210;
pub const SELECT_ALL_CHANGES: i32 = 211;
pub const RETRY_SETTINGS: i32 = 212;

pub const STAGED: i32 = 118;
pub const LOCAL_PAGE: i32 = 119;
pub const HISTORY_PAGE_BUTTON: i32 = 123;
pub const REF_FILTER: i32 = 124;
pub const REFS: i32 = 125;
pub const STAGED_LABEL: i32 = 126;
pub const DESCRIPTION: i32 = 127;
pub const SPLIT_OLD: i32 = 128;
pub const SPLIT_NEW: i32 = 129;
pub const DIFF_MODE: i32 = 130;
pub const HISTORY_LIST: i32 = 131;
pub const TAB_COMMIT: i32 = 132;
pub const TAB_CHANGES: i32 = 133;
pub const TAB_TREE: i32 = 134;
pub const REVISION_SUMMARY: i32 = 135;
pub const REVISION_FILES: i32 = 136;
pub const REVISION_TITLE: i32 = 137;
pub const LOAD_MORE: i32 = 138;
pub const BRANCH_LABEL: i32 = 139;
pub const OLD_LABEL: i32 = 140;
pub const NEW_LABEL: i32 = 141;
pub const SIDEBAR_TITLE: i32 = 142;
pub const WORKSPACE_LABEL: i32 = 143;
pub const FILE_OPEN: i32 = 144;
pub const CHIP: i32 = 145;
pub const DIFF_HEADER: i32 = 146;
pub const FILES_HEADER: i32 = 147;
pub const SIDEBAR_DIVIDER: i32 = 148;
pub const FILES_DIVIDER: i32 = 149;
pub const INSPECTOR_DIVIDER: i32 = 150;
pub const STAGING_DIVIDER: i32 = 151;
pub enum Prompt {
    Input {
        title: String,
        description: Option<String>,
        initial: String,
    },
    Folder,
    Confirm(String),
    Details(String),
}

pub enum Event {
    Command(i32),
    Selection(i32),
    FoldersDropped(Vec<std::path::PathBuf>),
    Resize,
    Close,
    Wake,
    RenderDiff,
    RenderReferences,
}
