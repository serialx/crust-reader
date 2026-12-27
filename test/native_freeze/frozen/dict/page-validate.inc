    pub(super) fn validate_arena(arena: &[u8]) -> page::Result<()> {
        let page = page::Page::open(arena)?;
        for index in 0..page.element_count() {
            let (_, _, tag) = page.position(index)?;
            let element = page.element(index)?;
            match tag {
                1 => {
                    let line = element.line()?;
                    line.fonts()?;
                    line.block_style()?;
                    line.packed_data()?;
                    line.font_data()?;
                    line.ruby_offsets()?;
                    line.style_data()?;
                }
                2 => {
                    element.record()?;
                    element.image()?;
                }
                3 | 5 => {
                    element.record()?;
                }
                4 => {
                    element.record()?;
                    element.drop_cap_text()?;
                }
                _ => return Err(page::Error::Invalid),
            }
        }
        Ok(())
    }
