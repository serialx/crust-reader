//! Session-owned build transitions. Only the build field is borrowed during callbacks.
extern crate alloc;
use super::super::{
    abi::XpEpubRenderSpec,
    book_owner::{log, queries, FileSlot},
    page_owner::LoadError,
    Text,
};
use super::{
    book::{self, CssStatus},
    driver::{BuildOwner, Step},
    file::CacheFile,
    image::Physical,
    owner::{Progress, ReaderSection},
    services::{Init, Paths, Popup},
};
use crate::{app::abi, chapter::Options, section_cache};
use core::{ffi::c_void, ptr::NonNull};
use xp_core::section::{PARTIAL_VERSION, VERSION};
use xp_layout::chapter::assembly;

pub(super) fn header(spec: &XpEpubRenderSpec, pages: u16) -> [u32; 21] {
    [
        0,
        spec.font as u32,
        spec.compression.to_bits(),
        u32::from(spec.paragraph_spacing != 0),
        spec.paragraph_indent.into(),
        spec.alignment.into(),
        spec.width.into(),
        spec.height.into(),
        u32::from(spec.hyphenation != 0),
        u32::from(spec.embedded_style != 0),
        spec.layout_images().into(),
        u32::from(spec.focus_reading != 0),
        spec.character_spacing as u8 as u32,
        spec.word_spacing_percent.into(),
        spec.publisher_fonts.into(),
        pages.into(),
        0,
        0,
        0,
        0,
        0,
    ]
}

pub(super) fn options(spec: &XpEpubRenderSpec) -> Options {
    Options {
        alignment: spec.alignment,
        embedded: u8::from(spec.embedded_style != 0),
        images: spec.layout_images(),
        css_enabled: u8::from(spec.embedded_style != 0),
        assembly: assembly::Options {
            font: spec.font,
            compression: spec.compression,
            width: spec.width,
            height: spec.height,
            extra_spacing: spec.paragraph_spacing != 0,
            alignment: spec.alignment,
            indent_spaces: spec.paragraph_indent,
            character_spacing: spec.character_spacing,
            word_spacing: spec.word_spacing_percent,
            hyphenation: spec.hyphenation != 0,
            focus: spec.focus_reading != 0,
        },
    }
}

fn cleanup(
    paths: &Paths,
    output: &mut FileSlot,
    leaves: &super::super::abi::XpEpubLeaves,
    html: bool,
    error: LoadError,
) {
    output.close();
    if error != LoadError::Memory || !super::retain_on_shortage(leaves) {
        unsafe { (leaves.path_remove)(paths.temporary_cache.wire()) };
    }
    if html {
        unsafe { (leaves.path_remove)(paths.temporary_html.wire()) };
    }
}

impl ReaderSection {
    pub(in crate::app::epub) unsafe fn load_cache(
        raw: NonNull<Self>,
        spec: &XpEpubRenderSpec,
    ) -> bool {
        unsafe { Self::load(raw, &header(spec, 0)) }
    }

    pub(in crate::app::epub) unsafe fn html_cached(raw: NonNull<Self>) -> bool {
        let owner = raw.as_ptr();
        let mut path = Text::default();
        let mut digits = [0; 20];
        let spine = unsafe { (*owner).spine };
        if path
            .assign_parts(&[
                unsafe { queries::cache_bytes((*owner).book.as_ptr()) },
                b"/html/",
                if spine < 0 { b"-" } else { b"" },
                queries::decimal(u64::from(spine.unsigned_abs()), &mut digits),
                b".html",
            ])
            .is_err()
        {
            return false;
        }
        unsafe { ((*owner).resources.path_exists)(path.wire()) != 0 }
    }

    #[cfg(feature = "display-uc8253")]
    pub(in crate::app::epub) unsafe fn reserve_chapter(raw: NonNull<Self>) -> bool {
        let owner = raw.as_ptr();
        if unsafe { (*owner).build.is_some() || Self::html_cached(raw) } {
            return true;
        }
        unsafe {
            queries::reserve_chapter(
                (*owner).book.as_ptr(),
                (*owner).spine,
                &mut *Self::chapter_scratch(raw),
            )
        }
    }

    pub(in crate::app::epub) unsafe fn create(
        raw: NonNull<Self>,
        spec: &XpEpubRenderSpec,
        popup: Option<Popup>,
        runtime: &'static abi::Runtime,
    ) -> bool {
        unsafe {
            Self::launch(raw, spec, popup, runtime)
                && Self::advance(raw, 0, false)
                && Self::complete(raw)
        }
    }

    // Siblings: the preparation frame has returned before the parser can open a popup.
    #[inline(always)]
    pub(in crate::app::epub) unsafe fn launch(
        raw: NonNull<Self>,
        spec: &XpEpubRenderSpec,
        popup: Option<Popup>,
        runtime: &'static abi::Runtime,
    ) -> bool {
        unsafe { Self::start(raw, spec, popup, runtime) && Self::begin(raw, spec) }
    }

    #[inline(never)]
    unsafe fn start(
        raw: NonNull<Self>,
        spec: &XpEpubRenderSpec,
        popup: Option<Popup>,
        runtime: &'static abi::Runtime,
    ) -> bool {
        let owner = raw.as_ptr();
        let (resources, leaves, book, spine) = unsafe {
            (
                (*owner).resources,
                (*owner).leaves,
                (*owner).book,
                (*owner).spine,
            )
        };
        if unsafe { (*owner).build.is_some() } {
            log::message(
                leaves,
                1,
                b"SCT",
                format_args!("startBuild called while a build is already active"),
            );
            return false;
        }
        unsafe {
            leaves.font_release(resources.font_owner);
            (*owner).complete = false;
            (*owner).memory_failure = false;
            (*owner).readable.pages = if (*owner).readable.partial != 0 {
                (*owner).readable.partial_pages
            } else {
                0
            };
        }
        // Remove the stale binary before allocating the remaining preparation paths.
        let mut temporary = Text::default();
        if super::retry_allocation(
            resources,
            leaves,
            || temporary.assign_parts(&[unsafe { (*owner).path.bytes() }, b".part"]),
            Result::is_err,
        )
        .is_err()
        {
            unsafe { (*owner).memory_failure = true };
            return false;
        }
        if unsafe { (resources.path_exists)(temporary.wire()) } != 0 {
            unsafe { (leaves.path_remove)(temporary.wire()) };
        }
        drop(temporary);
        let (mut paths, href) = match super::retry_allocation(
            resources,
            leaves,
            || unsafe { Paths::prepare(book, spine) },
            |r| matches!(r, Err(LoadError::Memory)),
        ) {
            Ok(paths) => paths,
            Err(error) => {
                unsafe { (*owner).memory_failure = error == LoadError::Memory };
                return false;
            }
        };
        let mut directory = Text::default();
        let cache = unsafe { queries::cache_bytes(book.as_ptr()) };
        if super::retry_allocation(
            resources,
            leaves,
            || directory.assign_parts(&[cache, b"/sections"]),
            Result::is_err,
        )
        .is_err()
        {
            unsafe { (*owner).memory_failure = true };
            return false;
        }
        unsafe { (leaves.path_mkdir)(directory.wire()) };
        let reused = unsafe { (resources.path_exists)(paths.html.wire()) != 0 };
        let mut cached = reused;
        if reused {
            log::with_bytes(
                leaves,
                0,
                b"SCT",
                &[b"Reusing cached HTML ", paths.html.bytes()],
                format_args!(""),
            );
        } else {
            if super::retry_allocation(
                resources,
                leaves,
                || directory.assign_parts(&[cache, b"/html"]),
                Result::is_err,
            )
            .is_err()
            {
                unsafe { (*owner).memory_failure = true };
                return false;
            }
            unsafe { (leaves.path_mkdir)(directory.wire()) };
            let mut streamed = false;
            let mut size = 0;
            let mut attempt = 0;
            #[cfg(feature = "display-uc8253")]
            let mut retried_memory = false;
            while attempt < 3 {
                if attempt > 0 {
                    log::message(
                        leaves,
                        0,
                        b"SCT",
                        format_args!("Retrying stream (attempt {})...", attempt + 1),
                    );
                    unsafe { (runtime.delay_ms)(50) };
                }
                if unsafe { (resources.path_exists)(paths.temporary_html.wire()) } != 0 {
                    unsafe { (leaves.path_remove)(paths.temporary_html.wire()) };
                }
                let mut file = FileSlot::new();
                if !file.open(leaves, &paths.temporary_html, true, c"SCT") {
                    attempt += 1;
                    continue;
                }
                unsafe extern "C" fn write(
                    raw: *mut c_void,
                    bytes: *const u8,
                    length: usize,
                ) -> u8 {
                    (unsafe { (&mut *raw.cast::<FileSlot>()).write(bytes, length) } == length)
                        .into()
                }
                let mut stream = || unsafe {
                    queries::stream(
                        book.as_ptr(),
                        href.wire(),
                        8192,
                        0,
                        write,
                        (&mut file as *mut FileSlot).cast(),
                    ) != 0
                };
                #[cfg(feature = "display-uc8253")]
                {
                    streamed = if super::retain_on_shortage(leaves) {
                        unsafe {
                            (*Self::chapter_scratch(raw)).memory_failure = false;
                            queries::stream_chapter(
                                book.as_ptr(),
                                href.bytes(),
                                write,
                                (&mut file as *mut FileSlot).cast(),
                                &mut *Self::chapter_scratch(raw),
                            )
                        }
                    } else {
                        stream()
                    };
                }
                #[cfg(not(feature = "display-uc8253"))]
                {
                    streamed = stream();
                }
                size = file.size();
                file.close();
                if !streamed && unsafe { (resources.path_exists)(paths.temporary_html.wire()) } != 0
                {
                    unsafe { (leaves.path_remove)(paths.temporary_html.wire()) };
                    log::message(
                        leaves,
                        0,
                        b"SCT",
                        format_args!("Removed incomplete temp file after failed attempt"),
                    );
                }
                #[cfg(feature = "display-uc8253")]
                if !streamed
                    && super::retain_on_shortage(leaves)
                    && unsafe { (*Self::chapter_scratch(raw)).memory_failure }
                {
                    if retried_memory {
                        unsafe { (*owner).memory_failure = true };
                        return false;
                    }
                    retried_memory = true;
                    unsafe { leaves.font_release(resources.font_owner) };
                    continue;
                }
                if streamed {
                    break;
                }
                attempt += 1;
            }
            if !streamed {
                log::message(
                    leaves,
                    1,
                    b"SCT",
                    format_args!("Failed to stream item contents to temp file after retries"),
                );
                return false;
            }
            log::with_bytes(
                leaves,
                0,
                b"SCT",
                &[b"Streamed temp HTML to ", paths.temporary_html.bytes()],
                format_args!(" ({} bytes)", size),
            );
            if unsafe { (leaves.path_rename)(paths.temporary_html.wire(), paths.html.wire()) } != 0
            {
                cached = true;
            } else {
                log::message(
                    leaves,
                    0,
                    b"SCT",
                    format_args!("Failed to promote HTML cache; parsing from temp"),
                );
            }
        }
        drop(directory);
        drop(href);
        let mut output = FileSlot::new();
        if !output.open(leaves, &paths.temporary_cache, true, c"SCT") {
            if !reused {
                unsafe { (leaves.path_remove)(paths.temporary_html.wire()) };
            }
            return false;
        }
        let pages = unsafe { (*owner).readable.pages };
        section_cache::header(
            &mut CacheFile::writing(
                &paths.final_cache,
                &paths.temporary_cache,
                &mut output,
                resources,
                leaves,
            ),
            &header(spec, pages),
        );
        if super::retry_allocation(
            resources,
            leaves,
            || paths.select_html(cached),
            Result::is_err,
        )
        .is_err()
        {
            cleanup(&paths, &mut output, leaves, !reused, LoadError::Memory);
            unsafe { (*owner).memory_failure = true };
            return false;
        }
        let init = Init {
            #[cfg(feature = "vector-fonts")]
            policy: spec.publisher_fonts,
            book,
            resources,
            leaves,
            paths,
            output,
            pages,
            #[cfg(feature = "app-test")]
            metrics: unsafe { (leaves.build_metrics)().read() },
            allocator: unsafe { super::allocator::table(leaves) },
            image: Physical {
                flush: leaves.file_flush,
                lend: leaves.framebuffer_lend,
                restore: leaves.framebuffer_restore,
                delay: runtime.delay_ms,
            },
            now: runtime.now_ms,
            popup,
            css: None,
            toc: alloc::vec::Vec::new(),
            language: 0,
        };
        let mut pending = Some(init);
        let mut build = match super::retry_allocation(
            resources,
            leaves,
            || unsafe { BuildOwner::allocate(&mut pending) },
            Option::is_none,
        ) {
            Some(build) => build,
            None => {
                let mut init = pending.take().unwrap();
                log::message(leaves, 1, b"SCT", format_args!("OOM: BuildContext"));
                cleanup(
                    &init.paths,
                    &mut init.output,
                    leaves,
                    !reused,
                    LoadError::Memory,
                );
                unsafe { (*owner).memory_failure = true };
                return false;
            }
        };
        if spec.embedded_style != 0 {
            let cache = match super::retry_allocation(
                resources,
                leaves,
                || Text::copy(cache),
                Result::is_err,
            ) {
                Ok(cache) => cache,
                Err(_) => {
                    build.services().output(|file| {
                        cleanup(
                            &build.services().paths,
                            file,
                            leaves,
                            !cached,
                            LoadError::Memory,
                        )
                    });
                    unsafe { (*owner).memory_failure = true };
                    return false;
                }
            };
            match super::retry_allocation(
                resources,
                leaves,
                || build.load_css(&cache),
                |r| *r == CssStatus::LowMemory,
            ) {
                CssStatus::LowMemory => {
                    log::message(
                        leaves,
                        1,
                        b"SCT",
                        format_args!("Insufficient heap to hydrate CSS; section build deferred"),
                    );
                    build.clear_css();
                    build.services().output(|file| {
                        cleanup(
                            &build.services().paths,
                            file,
                            leaves,
                            !cached,
                            LoadError::Memory,
                        )
                    });
                    unsafe { (*owner).memory_failure = true };
                    return false;
                }
                CssStatus::Invalid => log::message(
                    leaves,
                    1,
                    b"SCT",
                    format_args!("Failed to load CSS from cache"),
                ),
                CssStatus::Complete => {}
            }
        }
        let toc = match super::retry_allocation(
            resources,
            leaves,
            || unsafe { book::toc(book, spine) },
            |r| matches!(r, Err(LoadError::Memory)),
        ) {
            Ok(toc) => toc,
            Err(error) => {
                unsafe { (*owner).memory_failure = error == LoadError::Memory };
                build.clear_css();
                build
                    .services()
                    .output(|file| cleanup(&build.services().paths, file, leaves, !reused, error));
                return false;
            }
        };
        let Some(language) = super::retry_allocation(
            resources,
            leaves,
            || Text::receive(|sink, raw| unsafe { queries::language(book.as_ptr(), sink, raw) }),
            Option::is_none,
        ) else {
            unsafe { (*owner).memory_failure = true };
            build.clear_css();
            build.services().output(|file| {
                cleanup(
                    &build.services().paths,
                    file,
                    leaves,
                    !reused,
                    LoadError::Memory,
                )
            });
            return false;
        };
        build.configure(toc, unsafe { leaves.hyphen_language(language.wire()) });
        #[cfg(feature = "complex-shaping")]
        crate::font_registry::shape_language(&language);
        drop(language);
        // Publish ownership before begin: begin failure follows abandon, including old-cache removal.
        unsafe {
            (*owner).progress = Progress::default();
            (*owner).build = Some(build);
        }
        true
    }

    #[inline(never)]
    unsafe fn begin(raw: NonNull<Self>, spec: &XpEpubRenderSpec) -> bool {
        let owner = raw.as_ptr();
        let leaves = unsafe { (*owner).leaves };
        let began = unsafe { (*owner).build.as_mut().unwrap().begin(&options(spec)) };
        if !began {
            log::message(leaves, 1, b"SCT", format_args!("Failed to begin parse"));
            unsafe { Self::fail_build(raw) };
            return false;
        }
        unsafe {
            (*owner).progress.total = (*owner).build.as_ref().unwrap().services().input.total()
        };
        true
    }

    pub(in crate::app::epub) unsafe fn advance(
        raw: NonNull<Self>,
        max: i32,
        yield_input: bool,
    ) -> bool {
        let owner = raw.as_ptr();
        let leaves = unsafe { (*owner).leaves };
        let Some(start) = (unsafe { (*owner).build.as_ref() }).map(|b| b.services().built.get())
        else {
            log::message(
                leaves,
                1,
                b"SCT",
                format_args!("buildSomeMore with no active build"),
            );
            return false;
        };
        #[cfg(feature = "complex-shaping")]
        let _scope = crate::font_registry::ShapeScope::begin();
        loop {
            match unsafe { (*owner).build.as_mut().unwrap().step() } {
                Step::Error => {
                    log::message(
                        leaves,
                        1,
                        b"SCT",
                        format_args!("Parse error during incremental build"),
                    );
                    unsafe { Self::fail_build(raw) };
                    return false;
                }
                Step::Done => return unsafe { Self::finish(raw) },
                Step::More => {}
            }
            let built = unsafe { (*owner).build.as_ref().unwrap().services().built.get() };
            if (max > 0 && i32::from(built) - i32::from(start) >= max)
                || (yield_input && unsafe { (leaves.input_raw_contact)() } != 0)
            {
                unsafe {
                    (*owner).progress.consumed =
                        (*owner).build.as_ref().unwrap().services().input.consumed()
                };
                return true;
            }
        }
    }

    unsafe fn finish(raw: NonNull<Self>) -> bool {
        let owner = raw.as_ptr();
        if !unsafe { (*owner).build.as_mut().unwrap().finish() } {
            log::message(
                unsafe { (*owner).leaves },
                1,
                b"SCT",
                format_args!("Parse finalize failed; abandoning section build"),
            );
            unsafe { Self::fail_build(raw) };
            return false;
        }
        let build = unsafe { (*owner).build.as_ref().unwrap() };
        let services = build.services();
        if services.paths.parse.bytes() != services.paths.html.bytes()
            && unsafe {
                (services.leaves.path_rename)(
                    services.paths.temporary_html.wire(),
                    services.paths.html.wire(),
                )
            } == 0
        {
            log::message(
                services.leaves,
                0,
                b"SCT",
                format_args!("Failed to promote HTML cache, removing temp"),
            );
            unsafe { (services.leaves.path_remove)(services.paths.temporary_html.wire()) };
        }
        let committed = services.commit(VERSION, 0, 0);
        let built = services.built.get();
        build.clear_css();
        let build = unsafe { (*owner).build.take() };
        drop(build);
        unsafe {
            (*owner).readable.partial = 0;
            (*owner).readable.partial_pages = 0;
            (*owner).readable.pages = if committed { built } else { 0 };
            if committed {
                (*owner).complete = true;
                (*owner).leaves.font_release((*owner).resources.font_owner);
            }
        }
        committed
    }

    pub(in crate::app::epub) unsafe fn suspend(raw: NonNull<Self>) {
        let owner = raw.as_ptr();
        let Some(build) = (unsafe { (*owner).build.as_ref() }) else {
            return;
        };
        let services = build.services();
        let built = services.built.get();
        let readable = unsafe { (*owner).readable };
        let mut committed = false;
        if built > 0 && (readable.partial == 0 || built > readable.partial_pages) {
            let consumed = services.input.consumed();
            let total = unsafe { (*owner).progress.total };
            committed = services.commit(PARTIAL_VERSION, consumed, total);
            if committed {
                unsafe {
                    (*owner).readable.partial = 1;
                    (*owner).readable.partial_pages = built;
                    (*owner).readable.consumed = consumed;
                    (*owner).readable.total = total;
                }
                log::message(
                    services.leaves,
                    2,
                    b"SCT",
                    format_args!("Suspended build: {} pages persisted", built),
                );
            }
        }
        unsafe { Self::release_build(raw, !committed, false) };
        unsafe {
            (*owner).complete = false;
            (*owner).readable.pages = if (*owner).readable.partial != 0 {
                (*owner).readable.partial_pages
            } else {
                0
            };
        }
    }

    unsafe fn fail_build(raw: NonNull<Self>) {
        #[cfg(feature = "display-uc8253")]
        {
            let owner = raw.as_ptr();
            let build = unsafe { (*owner).build.as_ref().expect("active section build") };
            if build.services().memory_failure.get() {
                use super::super::render_resources::physical::{Physical, Query};
                if build.services().leaves.query(Query::UsesBandPath) != 0 {
                    unsafe {
                        (*owner).memory_failure = true;
                        // The published page can still refer to bytes in the unfinished section.
                        Self::release_build(raw, false, false);
                        (*owner).readable.pages = (*owner).readable.partial_pages;
                    }
                    return;
                }
            }
        }
        unsafe { Self::abandon(raw) };
    }

    pub(in crate::app::epub) unsafe fn abandon(raw: NonNull<Self>) {
        let owner = raw.as_ptr();
        if unsafe { (*owner).build.is_none() } {
            return;
        }
        unsafe { Self::release_build(raw, true, true) };
        unsafe {
            (*owner).complete = false;
            (*owner).readable.partial = 0;
            (*owner).readable.partial_pages = 0;
            (*owner).readable.pages = 0;
        }
    }

    unsafe fn release_build(raw: NonNull<Self>, remove_binary: bool, remove_final: bool) {
        let owner = raw.as_ptr();
        let build = unsafe { (*owner).build.as_mut().unwrap() };
        build.abort();
        build.clear_css();
        let s = build.services();
        if remove_binary {
            s.output(|file| {
                if file.is_open() {
                    file.close();
                    unsafe { (s.leaves.path_remove)(s.paths.temporary_cache.wire()) };
                }
            });
        }
        if remove_final && unsafe { (s.resources.path_exists)(s.paths.final_cache.wire()) } != 0 {
            unsafe { (s.leaves.path_remove)(s.paths.final_cache.wire()) };
        }
        if s.paths.parse.bytes() != s.paths.html.bytes()
            && unsafe { (s.resources.path_exists)(s.paths.temporary_html.wire()) } != 0
        {
            unsafe { (s.leaves.path_remove)(s.paths.temporary_html.wire()) };
        }
        let build = unsafe { (*owner).build.take() };
        drop(build);
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_section_spec(
    spec: &XpEpubRenderSpec,
    fields: *mut [u32; 21],
    flags: *mut [u8; 6],
) {
    let resolved = options(spec);
    unsafe {
        fields.write(header(spec, 3));
        flags.write([
            resolved.assembly.extra_spacing.into(),
            resolved.assembly.hyphenation.into(),
            resolved.assembly.focus.into(),
            resolved.embedded,
            resolved.css_enabled,
            resolved.images,
        ]);
    }
}
