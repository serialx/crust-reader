//! Modal option input. The SDK owns touch hit testing and publication.
#![forbid(unsafe_code)]

#[repr(C)]
#[derive(Default)]
pub struct Decision {
    pub selected: i32,
    pub highlight: bool,
    pub confirm: bool,
    pub dismiss: bool,
    pub consumed: bool,
}

pub fn buttons(
    selected: i32,
    count: i32,
    previous: bool,
    next: bool,
    confirm: bool,
    back: bool,
) -> Decision {
    let mut result = Decision {
        selected,
        consumed: true,
        ..Decision::default()
    };
    if (previous || next) && count > 0 {
        result.selected = if previous {
            if selected == 0 {
                count - 1
            } else {
                selected.saturating_sub(1)
            }
        } else if selected >= count - 1 {
            0
        } else {
            selected + 1
        };
        result.highlight = true;
    } else if confirm {
        result.confirm = true;
    } else {
        result.dismiss = back;
    }
    result
}

pub fn touch(
    selected: i32,
    ready: bool,
    release: bool,
    inside_screen: bool,
    option: i32,
    chrome: bool,
    pressed: i32,
) -> Decision {
    // A release with negative coordinates is a swipe end and falls through.
    let mut result = Decision {
        selected,
        consumed: !release || inside_screen,
        ..Decision::default()
    };
    if !ready {
        return result;
    }
    if option != i32::MIN {
        result.selected = option;
        result.confirm = true;
        result.consumed = true;
    } else if chrome {
        result.consumed = true;
    } else if release && inside_screen {
        result.dismiss = true;
    } else if pressed != i32::MIN && selected != pressed {
        result.selected = pressed;
        result.highlight = true;
    }
    result
}

pub fn window(
    first: i32,
    selected: i32,
    visible: i32,
    count: i32,
    follow: bool,
    scroll: i32,
) -> i32 {
    if visible <= 0 || count <= visible {
        return 0;
    }
    let mut top = first;
    if follow {
        // Match the SDK's listTopIndexFor argument widths.
        let rows = visible as u16;
        let total = count as u16;
        let index = selected as i16;
        let limit = total.saturating_sub(rows);
        let mut start = (first as u16).min(limit);
        if rows == 0 {
            start = 0;
        } else if index >= 0 && index < total as i16 {
            start = start.clamp((index as u16 + 1).saturating_sub(rows), index as u16);
        }
        top = start.min(limit).into();
    }
    top.saturating_add(scroll.clamp(-count, count))
        .clamp(0, count - visible)
}
