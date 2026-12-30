use crate::picker::icons::Icons;
use unicode_width::UnicodeWidthStr;

/// Footer chips in display order. `? help` is required and always kept.
/// Lower-priority chips drop off the right when the row is too narrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hint {
    pub key: &'static str,
    pub label: &'static str,
    pub short: &'static str,
    pub required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipStyle {
    Full,
    Short,
    KeyOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FittedChip {
    pub key: &'static str,
    pub text: String,
    pub required: bool,
}

const CONFIRM_HINTS: &[Hint] = &[
    Hint {
        key: "enter",
        label: "confirm",
        short: "yes",
        required: false,
    },
    Hint {
        key: "^x",
        label: "confirm",
        short: "yes",
        required: false,
    },
    Hint {
        key: "esc",
        label: "cancel",
        short: "no",
        required: false,
    },
    Hint {
        key: "?",
        label: "help",
        short: "help",
        required: true,
    },
];

const HINTS: &[Hint] = &[
    Hint {
        key: "enter",
        label: "switch",
        short: "go",
        required: false,
    },
    Hint {
        key: "^p",
        label: "preview",
        short: "prev",
        required: false,
    },
    Hint {
        key: "^n",
        label: "new",
        short: "new",
        required: false,
    },
    Hint {
        key: "^x",
        label: "kill",
        short: "kill",
        required: false,
    },
    Hint {
        key: "^r",
        label: "rename",
        short: "ren",
        required: false,
    },
    Hint {
        key: "esc",
        label: "quit",
        short: "quit",
        required: false,
    },
    Hint {
        key: "^s",
        label: "start",
        short: "start",
        required: false,
    },
    Hint {
        key: "^u",
        label: "update",
        short: "upd",
        required: false,
    },
    Hint {
        key: "?",
        label: "help",
        short: "help",
        required: true,
    },
];

fn icon_for(icons: Icons, key: &str) -> &'static str {
    match key {
        "enter" => icons.enter(),
        "^p" => icons.preview(),
        "^n" => icons.new_session(),
        "^x" => icons.kill(),
        "^r" => icons.rename(),
        "esc" => icons.close(),
        "^s" => icons.start(),
        "^u" => icons.update(),
        "?" => icons.help(),
        _ => "",
    }
}

pub fn chip_text(hint: &Hint, icons: Icons, style: ChipStyle) -> String {
    let icon = icon_for(icons, hint.key);
    match style {
        ChipStyle::Full => format!(" {icon} {} {} ", hint.key, hint.label),
        ChipStyle::Short => format!(" {} {} ", hint.key, hint.short),
        ChipStyle::KeyOnly => format!(" {} ", hint.key),
    }
}

pub fn chip_width(text: &str) -> usize {
    text.width()
}

/// Choose a single footer row that fits `width` columns.
/// Tries full labels, then short labels, then key-only chips, dropping
/// lower-priority optional chips rather than clipping one partway.
pub fn fit_footer(width: usize, icons: Icons) -> Vec<FittedChip> {
    fit_hints(width, icons, HINTS)
}

pub fn fit_confirm_footer(width: usize, icons: Icons) -> Vec<FittedChip> {
    fit_hints(width, icons, CONFIRM_HINTS)
}

fn fit_hints(width: usize, icons: Icons, hints: &[Hint]) -> Vec<FittedChip> {
    for style in [ChipStyle::Full, ChipStyle::Short, ChipStyle::KeyOnly] {
        if let Some(fitted) = fit_with_style(width, icons, style, hints) {
            return fitted;
        }
    }
    // Even `?` alone may be wider than a pathological width; still return it
    // so the help affordance is never omitted.
    let help = hints.iter().find(|hint| hint.required).unwrap();
    vec![FittedChip {
        key: help.key,
        text: chip_text(help, icons, ChipStyle::KeyOnly),
        required: true,
    }]
}

fn fit_with_style(
    width: usize,
    icons: Icons,
    style: ChipStyle,
    hints: &[Hint],
) -> Option<Vec<FittedChip>> {
    let help = hints.iter().find(|hint| hint.required)?;
    let help_text = chip_text(help, icons, style);
    let help_width = chip_width(&help_text);
    if help_width > width {
        return None;
    }

    let mut chosen: Vec<FittedChip> = Vec::new();
    let mut used = 0usize;
    for hint in hints.iter().filter(|hint| !hint.required) {
        let text = chip_text(hint, icons, style);
        let next = used + chip_width(&text);
        if next + help_width <= width {
            used = next;
            chosen.push(FittedChip {
                key: hint.key,
                text,
                required: false,
            });
        }
    }
    chosen.push(FittedChip {
        key: help.key,
        text: help_text,
        required: true,
    });
    Some(chosen)
}

#[cfg(test)]
pub fn footer_width(chips: &[FittedChip]) -> usize {
    chips.iter().map(|chip| chip_width(&chip.text)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_fits(width: usize, icons: Icons) {
        let chips = fit_footer(width, icons);
        assert!(
            chips.iter().any(|chip| chip.key == "?"),
            "help chip missing at width {width}"
        );
        assert!(
            footer_width(&chips) <= width || width < 3,
            "footer overflow at width {width}: {} > {width} ({chips:?})",
            footer_width(&chips)
        );
        // Required chip is last so action chips stay in priority order.
        assert_eq!(chips.last().map(|chip| chip.key), Some("?"));
    }

    #[test]
    fn help_always_shows_and_nothing_overflows() {
        for icons in [Icons { enabled: true }, Icons { enabled: false }] {
            for width in [12, 20, 36, 50, 60, 80, 140] {
                assert_fits(width, icons);
            }
        }
    }

    #[test]
    fn wide_row_keeps_full_priority_set() {
        let chips = fit_footer(140, Icons { enabled: false });
        let keys: Vec<_> = chips.iter().map(|chip| chip.key).collect();
        assert_eq!(
            keys,
            vec!["enter", "^p", "^n", "^x", "^r", "esc", "^s", "^u", "?"]
        );
        assert!(chips.iter().any(|chip| chip.text.contains("switch")));
        assert!(chips.iter().any(|chip| chip.text.contains("help")));
    }

    #[test]
    fn sixty_columns_keeps_help_and_primary_actions() {
        let chips = fit_footer(60, Icons { enabled: false });
        let keys: Vec<_> = chips.iter().map(|chip| chip.key).collect();
        assert!(keys.contains(&"enter"));
        assert!(keys.contains(&"?"));
        assert!(footer_width(&chips) <= 60);
    }

    #[test]
    fn eighty_columns_fits_without_clipping() {
        for icons in [Icons { enabled: true }, Icons { enabled: false }] {
            let chips = fit_footer(80, icons);
            assert!(footer_width(&chips) <= 80);
            assert!(chips.iter().any(|chip| chip.key == "?"));
        }
    }

    #[test]
    fn very_narrow_row_still_shows_help() {
        let chips = fit_footer(8, Icons { enabled: false });
        assert_eq!(chips.iter().filter(|chip| chip.key == "?").count(), 1);
        assert!(chips
            .iter()
            .all(|chip| chip.required || chip_width(&chip.text) <= 8));
    }

    #[test]
    fn drops_lower_priority_before_higher_priority() {
        let chips = fit_footer(40, Icons { enabled: false });
        let keys: Vec<_> = chips.iter().map(|chip| chip.key).collect();
        if keys.contains(&"^s") {
            assert!(keys.contains(&"enter"));
        }
        if keys.contains(&"^r") {
            assert!(keys.contains(&"^x") || keys.contains(&"^n") || keys.contains(&"enter"));
        }
    }

    #[test]
    fn confirm_footer_keeps_help_and_confirm_keys() {
        for icons in [Icons { enabled: true }, Icons { enabled: false }] {
            for width in [12, 20, 36, 50, 80, 140] {
                let chips = fit_confirm_footer(width, icons);
                assert!(
                    chips.iter().any(|chip| chip.key == "?"),
                    "help chip missing at width {width}"
                );
                assert!(
                    footer_width(&chips) <= width || width < 3,
                    "confirm footer overflow at width {width}"
                );
                assert_eq!(chips.last().map(|chip| chip.key), Some("?"));
            }
        }
        let chips = fit_confirm_footer(80, Icons { enabled: false });
        let keys: Vec<_> = chips.iter().map(|chip| chip.key).collect();
        assert!(keys.contains(&"enter"));
        assert!(keys.contains(&"^x"));
        assert!(keys.contains(&"esc"));
        assert!(chips.iter().any(|chip| chip.text.contains("confirm")));
    }
}
