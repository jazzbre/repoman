pub(crate) const fn rgb(red: u32, green: u32, blue: u32) -> u32 {
    red | (green << 8) | (blue << 16)
}

pub(crate) fn blend(color: u32, background: u32, background_share: u32) -> u32 {
    let channel = |shift: u32| {
        let from = (color >> shift) & 0xFF;
        let to = (background >> shift) & 0xFF;
        ((from * (255 - background_share) + to * background_share) / 255) << shift
    };
    channel(0) | channel(8) | channel(16)
}

#[cfg_attr(target_os = "macos", derive(serde::Serialize))]
pub(crate) struct ChipStyle {
    pub fill: u32,
    pub border: u32,
    pub ink: u32,
}

#[cfg_attr(target_os = "macos", derive(serde::Serialize))]
pub(crate) struct Palette {
    pub chrome: u32,
    pub canvas: u32,
    pub panel: u32,
    pub inspect: u32,
    pub field: u32,
    pub button: u32,
    pub edge: u32,
    pub ink: u32,
    pub muted: u32,
    pub disabled: u32,
    pub accent: u32,
    pub selected: u32,
    pub inactive_selection: u32,
    pub added_ink: u32,
    pub removed_ink: u32,
    pub added_line: u32,
    pub removed_line: u32,
}

pub(crate) static DARK: Palette = Palette {
    chrome: rgb(4, 8, 20),
    canvas: rgb(14, 20, 32),
    panel: rgb(23, 29, 42),
    inspect: rgb(32, 38, 52),
    field: rgb(37, 44, 57),
    button: rgb(53, 60, 73),
    edge: rgb(71, 70, 80),
    ink: rgb(238, 231, 223),
    muted: rgb(191, 180, 174),
    disabled: rgb(146, 137, 139),
    accent: rgb(205, 169, 145),
    selected: rgb(120, 96, 88),
    inactive_selection: rgb(68, 58, 58),
    added_ink: rgb(165, 206, 176),
    removed_ink: rgb(227, 170, 165),
    added_line: rgb(41, 63, 56),
    removed_line: rgb(72, 46, 54),
};

pub(crate) static LIGHT: Palette = Palette {
    chrome: rgb(238, 241, 244),
    canvas: rgb(252, 251, 249),
    panel: rgb(242, 241, 238),
    inspect: rgb(250, 248, 244),
    field: rgb(255, 255, 255),
    button: rgb(227, 231, 234),
    edge: rgb(180, 189, 197),
    ink: rgb(32, 41, 54),
    muted: rgb(70, 85, 104),
    disabled: rgb(104, 114, 123),
    accent: rgb(25, 87, 134),
    selected: rgb(181, 216, 244),
    inactive_selection: rgb(215, 228, 238),
    added_ink: rgb(36, 94, 54),
    removed_ink: rgb(141, 53, 64),
    added_line: rgb(217, 239, 223),
    removed_line: rgb(248, 220, 224),
};

pub(crate) static REPO: Palette = Palette {
    chrome: rgb(9, 23, 45),
    canvas: rgb(14, 33, 59),
    panel: rgb(20, 45, 75),
    inspect: rgb(24, 53, 83),
    field: rgb(25, 57, 84),
    button: rgb(35, 73, 105),
    edge: rgb(63, 100, 130),
    ink: rgb(224, 239, 255),
    muted: rgb(171, 197, 223),
    disabled: rgb(135, 164, 190),
    accent: rgb(116, 205, 255),
    selected: rgb(40, 89, 124),
    inactive_selection: rgb(34, 63, 96),
    added_ink: rgb(169, 227, 180),
    removed_ink: rgb(255, 183, 189),
    added_line: rgb(33, 76, 68),
    removed_line: rgb(87, 53, 68),
};

#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn file_badge(status: &str) -> (&str, u32) {
    match status {
        "New" => ("+", rgb(70, 167, 90)),
        "Added" | "A" => ("A", rgb(51, 114, 181)),
        "Deleted" | "D" => ("D", rgb(186, 65, 64)),
        "Missing" => ("−", rgb(181, 96, 65)),
        "Ignored" => ("I", rgb(98, 109, 124)),
        "Renamed" | "R" => ("R", rgb(92, 144, 191)),
        status if crate::vcs::CONFLICT_STATUSES.contains(&status) => ("!", rgb(207, 89, 82)),
        "Modified" | "M" | "Properties" => ("M", rgb(187, 149, 43)),
        _ => ("•", rgb(105, 126, 150)),
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[cfg_attr(target_os = "macos", derive(serde::Serialize))]
pub(crate) struct ConflictColors {
    pub bands: [u32; 3],
    pub bar: u32,
    pub bar_ink: u32,
    pub current: u32,
    pub mark: u32,
}

impl Palette {
    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn conflict_colors(&self) -> ConflictColors {
        ConflictColors {
            bands: [self.added_line, self.inspect, self.inactive_selection],
            bar: blend(self.accent, self.canvas, 70),
            bar_ink: self.canvas,
            current: self.accent,
            mark: blend(self.accent, self.canvas, 110),
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn graph_colors(&self) -> [u32; 6] {
        [self.accent, rgb(119, 187, 101), rgb(72, 166, 228), rgb(201, 124, 206), rgb(238, 127, 99), rgb(99, 196, 185)]
    }

    pub(crate) fn head_row(&self) -> u32 {
        blend(self.accent, self.canvas, 195)
    }

    pub(crate) fn changed_words(&self) -> [u32; 2] {
        [blend(self.added_ink, self.added_line, 200), blend(self.removed_ink, self.removed_line, 200)]
    }

    pub(crate) fn reference_chip(&self, kind: crate::vcs::history::LabelKind) -> ChipStyle {
        use crate::vcs::history::LabelKind;
        match kind {
            LabelKind::Current => ChipStyle { fill: self.accent, border: self.accent, ink: self.canvas },
            LabelKind::Branch => ChipStyle { fill: self.inactive_selection, border: self.inactive_selection, ink: self.ink },
            LabelKind::Remote => ChipStyle { fill: self.canvas, border: self.edge, ink: self.muted },
            LabelKind::Tag => ChipStyle { fill: self.button, border: self.button, ink: self.ink },
        }
    }
}
