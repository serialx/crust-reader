            // SelectionIo::Directory checks size and alignment in C++.
            // Its four HalFile handles live only for this registry call.
            let mut context = core::mem::MaybeUninit::<[usize; 64]>::uninit();
            let storage = context.as_mut_ptr().cast();
            let mut registry = core::mem::MaybeUninit::uninit();
            // SAFETY: the native owner constructs both directory pairs here and
            // lends their registry only until the matching close below.
            selection_render::xp_selection_directory(storage, registry.as_mut_ptr());
            let name = crate::settings::table::record()
                .field(xp_ui::settings::table::record::at::dictionaryName);
            let found = crate::dictionary::registry::xp_dictionary_registry(
                registry.as_ptr(),
                name,
                CStr::from_ptr(name.cast()).to_bytes().len(),
                false,
            );
            selection_render::xp_selection_close(storage);
            found