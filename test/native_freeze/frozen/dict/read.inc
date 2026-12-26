    unsafe fn dictionary_value(&self) -> (u8, usize) {
        let Some(folders) = &self.folders else {
            return (0, 1);
        };
        let name = CStr::from_ptr(text(at::dictionaryName));
        let selected = (0..folders.count())
            .find(|&i| folders.name(i) == name)
            .map_or(0, |i| i + 1);
        (selected as u8, folders.count() + 1)
    }
