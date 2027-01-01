use super::super::{items::Items, log, zip::Archive, Metadata, Text, Vec};
use super::{diagnostics, Document, Kind, Writer};
use core::{ffi::c_void, slice};
use xp_core::{
    book::{document as policy, residual_abi::*},
    epub::{decode_href, normalize_href, opf},
};

#[derive(Default)]
pub(in super::super) struct Paths {
    pub base: Text,
    pub ncx: Text,
    pub nav: Text,
    pub css: Vec<Text>,
}
struct Guide {
    html: Text,
    base: Text,
    image: Text,
}
struct Context<'a, 'source, 'path> {
    items: &'a Items<'source>,
    archive: Option<&'a mut Archive<'path>>,
    kind: Kind,
    library: bool,
    paths: &'a mut Paths,
    metadata: &'a mut Metadata,
    writer: Option<&'a mut Writer<'path>>,
    parser: Option<Document<'a, 'path>>,
    opf_path: Text,
    nav_base: Text,
    size: usize,
    guide: Option<Guide>,
    source_cover: bool,
    failed: bool,
}

fn base(path: &[u8]) -> &[u8] {
    &path[..path
        .iter()
        .rposition(|&byte| byte == b'/')
        .map_or(0, |index| index + 1)]
}

// Keep the context in the audited caller frame on both load paths.
#[inline(always)]
pub(in super::super) fn parse<'source, 'path>(
    items: &Items<'source>,
    archive: Option<&mut Archive<'path>>,
    kind: Kind,
    library: bool,
    paths: &mut Paths,
    metadata: &mut Metadata,
    writer: Option<&mut Writer<'path>>,
    missing_cover: Option<&mut bool>,
) -> bool {
    let mut context = Context {
        items,
        archive,
        kind,
        library,
        paths,
        metadata,
        writer,
        parser: None,
        opf_path: Text::default(),
        nav_base: Text::default(),
        size: 0,
        guide: None,
        source_cover: missing_cover.is_some(),
        failed: false,
    };
    let ok = context.run();
    if let Some(missing) = missing_cover {
        *missing = context.metadata.cover.is_empty()
            && context
                .parser
                .as_ref()
                .is_some_and(|parser| parser.value(opf::GUIDE).is_empty());
    }
    ok && !context.failed
}

// Sync walks container.xml and the unmodified OPF member name on the same
// open ZIP cursor. It stops at metadata and accepts a successful short pass.
#[inline(never)]
pub(in super::super) fn sync_metadata(
    items: &Items<'_>,
    copy: impl FnOnce(&[u8], &[u8], &[u8], Option<f32>),
) -> Result<(), ()> {
    let mut archive = Archive::new(items.path, items.resources, items.leaves);
    if !archive.open() {
        log::with_bytes(
            items.leaves,
            0,
            b"EBP",
            &[
                b"Could not open ePub for sync metadata: ",
                items.path.bytes(),
            ],
            format_args!(""),
        );
        return Err(());
    }
    let path = container_path(items, &mut archive)?;
    let size = archive.lookup(path.bytes()).ok_or(())?.uncompressed_size;
    let mut document = Document::new(
        items.leaves,
        Kind::Opf,
        base(path.bytes()),
        size as usize,
        true,
        None,
    )?;
    let ok = unsafe {
        archive.stream(
            path.bytes(),
            1024,
            true,
            write,
            (&mut document as *mut Document<'_, '_>).cast(),
        )
    };
    archive.close();
    if !ok {
        return Err(());
    }
    let super::Pass::Opf(pass) = &document.pass else {
        return Err(());
    };
    copy(
        pass.parser.value(opf::ISBN),
        pass.parser.value(opf::ASIN),
        pass.parser.value(opf::SERIES),
        pass.parser.index(),
    );
    Ok(())
}

#[inline(never)]
fn container_path(items: &Items<'_>, archive: &mut Archive<'_>) -> Result<Text, ()> {
    let mut container = Context {
        items,
        archive: Some(archive),
        kind: Kind::Container,
        library: false,
        paths: &mut Paths::default(),
        metadata: &mut Metadata::default(),
        writer: None,
        parser: None,
        opf_path: Text::default(),
        nav_base: Text::default(),
        size: 0,
        guide: None,
        source_cover: false,
        failed: false,
    };
    if !container.run() || container.failed {
        return Err(());
    }
    Ok(container.opf_path)
}

#[cfg(crust_shipping)]
pub(in super::super) fn series(
    items: &Items<'_>,
    output: &mut crate::app::epub::vocabulary::Series,
) -> Result<(), ()> {
    let mut context = Context {
        items,
        archive: None,
        kind: Kind::Opf,
        library: false,
        paths: &mut Paths::default(),
        metadata: &mut Metadata::default(),
        writer: None,
        parser: None,
        opf_path: Text::default(),
        nav_base: Text::default(),
        size: 0,
        guide: None,
        source_cover: false,
        failed: false,
    };
    for op in [
        XP_BOOK_DOCUMENT_FIND,
        XP_BOOK_DOCUMENT_BASE,
        XP_BOOK_DOCUMENT_SIZE,
    ] {
        if context.call(op, 0)? == 0 {
            return Err(());
        }
    }
    context.parser = Some(Document::new(
        items.leaves,
        Kind::Opf,
        context.paths.base.bytes(),
        context.size,
        true,
        None,
    )?);
    if context.call(XP_BOOK_DOCUMENT_READ, 1024)? == 0 {
        return Err(());
    }
    let super::Pass::Opf(pass) = &context.parser.as_ref().ok_or(())?.pass else {
        return Err(());
    };
    if !pass.metadata_complete() {
        return Err(());
    }
    output.set(pass.parser.value(opf::SERIES), pass.parser.index());
    Ok(())
}

impl Context<'_, '_, '_> {
    fn run(&mut self) -> bool {
        let library = self.library;
        match self.kind {
            Kind::Container => policy::container(self),
            Kind::Opf => policy::opf(self, library),
            Kind::Nav => policy::toc(self, true),
            Kind::Ncx => policy::toc(self, false),
            Kind::Encryption => false,
        }
    }
    fn path(&self) -> &[u8] {
        Self::member(self.kind, self.paths, &self.opf_path)
    }
    fn member<'a>(kind: Kind, paths: &'a Paths, opf: &'a Text) -> &'a [u8] {
        match kind {
            Kind::Container => b"META-INF/container.xml",
            Kind::Nav => paths.nav.bytes(),
            Kind::Ncx => paths.ncx.bytes(),
            _ => opf.bytes(),
        }
    }
    fn call(&mut self, operation: u32, chunk: usize) -> Result<usize, ()> {
        match operation {
            XP_BOOK_DOCUMENT_FIND => {
                let mut paths = Paths::default();
                let mut metadata = Metadata::default();
                let mut container = Context {
                    items: self.items,
                    archive: self.archive.as_deref_mut(),
                    kind: Kind::Container,
                    library: self.library,
                    paths: &mut paths,
                    metadata: &mut metadata,
                    writer: None,
                    parser: None,
                    opf_path: Text::default(),
                    nav_base: Text::default(),
                    size: 0,
                    guide: None,
                    source_cover: false,
                    failed: false,
                };
                let ok = container.run() && !container.failed;
                self.opf_path = core::mem::take(&mut container.opf_path);
                Ok(usize::from(ok))
            }
            XP_BOOK_DOCUMENT_BASE => {
                if self.kind == Kind::Opf {
                    self.paths
                        .base
                        .assign(base(self.opf_path.bytes()))
                        .map_err(|_| ())?;
                } else if self.kind == Kind::Nav {
                    self.nav_base
                        .assign(base(self.paths.nav.bytes()))
                        .map_err(|_| ())?;
                }
                Ok(1)
            }
            XP_BOOK_DOCUMENT_SIZE => {
                let size = if self.archive.is_some() {
                    // Library continues from the container's directory cursor using
                    // the literal rootfile. Reader starts over for duplicate names.
                    let path = Self::member(self.kind, self.paths, &self.opf_path);
                    let archive = self.archive.as_mut().ok_or(())?;
                    let normalized;
                    let name = if self.library {
                        path
                    } else {
                        normalized = self.items.normalize(path).ok_or(())?;
                        if !self.source_cover {
                            archive.restart_member_search();
                        }
                        &normalized
                    };
                    archive.lookup(name).map(|entry| entry.uncompressed_size)
                } else {
                    self.items.size(self.path())
                };
                let Some(size) = size else {
                    return Ok(0);
                };
                self.size = size as usize;
                Ok(1)
            }
            XP_BOOK_DOCUMENT_SETUP => {
                let base = match self.kind {
                    Kind::Container => &[][..],
                    Kind::Nav => self.nav_base.bytes(),
                    _ => self.paths.base.bytes(),
                };
                self.parser = Document::new(
                    self.items.leaves,
                    self.kind,
                    base,
                    self.size,
                    self.library && self.kind == Kind::Opf,
                    self.writer.take(),
                )
                .ok();
                Ok(usize::from(self.parser.is_some()))
            }
            XP_BOOK_DOCUMENT_READ => {
                let path = Self::member(self.kind, self.paths, &self.opf_path);
                let parser = self.parser.as_mut().ok_or(())?;
                if let Some(archive) = self.archive.as_mut() {
                    let normalized;
                    let name = if self.library {
                        path
                    } else {
                        normalized = self.items.normalize(path).ok_or(())?;
                        &normalized
                    };
                    return Ok(usize::from(unsafe {
                        archive.stream(
                            name,
                            chunk,
                            parser.metadata_only,
                            write,
                            (parser as *mut Document<'_, '_>).cast(),
                        )
                    }));
                }
                Ok(usize::from(unsafe {
                    self.items.stream(
                        path,
                        chunk,
                        parser.metadata_only,
                        write,
                        (parser as *mut Document<'_, '_>).cast(),
                    )
                }))
            }
            XP_BOOK_DOCUMENT_GUIDE_LOAD => {
                let path = self.parser.as_ref().ok_or(())?.value(opf::GUIDE);
                let Some(contents) = self.items.memory(path, true) else {
                    return Ok(0);
                };
                let html = Text::copy(contents.bytes()).map_err(|_| ())?;
                drop(contents);
                self.guide = Some(Guide {
                    html,
                    base: Text::copy(base(path)).map_err(|_| ())?,
                    image: Text::default(),
                });
                Ok(1)
            }
            XP_BOOK_DOCUMENT_GUIDE_ASSIGN => {
                let guide = self.guide.as_ref().ok_or(())?;
                let mut joined = Text::default();
                joined
                    .assign_parts(&[guide.base.bytes(), guide.image.bytes()])
                    .map_err(|_| ())?;
                let mut decoded = Vec::new();
                decode_href(&mut decoded, joined.bytes()).map_err(|_| ())?;
                normalize_href(&mut self.metadata.cover, &decoded).map_err(|_| ())?;
                Ok(1)
            }
            XP_BOOK_DOCUMENT_GUIDE_RELEASE => {
                self.guide = None;
                Ok(1)
            }
            XP_BOOK_DOCUMENT_CSS => {
                let parser = self.parser.as_ref().ok_or(())?;
                if parser.css_count() != 0 {
                    let mut paths = Vec::new();
                    paths
                        .try_reserve_exact(parser.css_count())
                        .map_err(|_| ())?;
                    for index in 0..parser.css_count() {
                        paths.push(Text::copy(parser.value(32 + index as u32)).map_err(|_| ())?);
                    }
                    self.paths.css = paths;
                }
                Ok(1)
            }
            _ => Ok(0),
        }
    }
}
unsafe extern "C" fn write(raw: *mut c_void, bytes: *const u8, length: usize) -> u8 {
    let parser = unsafe { &mut *raw.cast::<Document<'_, '_>>() };
    let bytes = if length == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(bytes, length) }
    };
    let diagnostics = diagnostics::services(parser.leaves);
    u8::from(parser.write(bytes, &diagnostics) == length)
}

impl policy::Services for Context<'_, '_, '_> {
    fn call(&mut self, operation: u32, chunk: usize) -> usize {
        match self.call(operation, chunk) {
            Ok(value) => value,
            Err(()) => {
                self.failed = true;
                0
            }
        }
    }

    fn present(&mut self, field: u32) -> bool {
        if field == XP_BOOK_DOCUMENT_AUXILIARY {
            !self.path().is_empty()
        } else {
            self.parser
                .as_ref()
                .is_some_and(|parser| !parser.value(field).is_empty())
        }
    }

    fn assign(&mut self, field: u32, selection: policy::Assignment) -> bool {
        let result = if field == XP_BOOK_DOCUMENT_AUXILIARY {
            let Some(guide) = self.guide.as_mut() else {
                return false;
            };
            let Some(image) = selection.select(guide.html.bytes()) else {
                return false;
            };
            guide.image.assign(image).map_err(|_| ())
        } else {
            let value = self
                .parser
                .as_ref()
                .map_or(&[][..], |parser| parser.value(field));
            let Some(bytes) = selection.select(value) else {
                return false;
            };
            if self.kind == Kind::Container {
                self.opf_path.assign(bytes).map_err(|_| ())
            } else {
                match field {
                    opf::NCX => self.paths.ncx.assign(bytes).map_err(|_| ()),
                    opf::NAV => self.paths.nav.assign(bytes).map_err(|_| ()),
                    _ => self.metadata.assign(field, bytes),
                }
            }
        };
        self.failed |= result.is_err();
        true
    }

    fn log(&mut self, event: u32) {
        let (level, message): (u8, &[u8]) = match event {
            XP_BOOK_DOCUMENT_LOG_CONTAINER_SIZE => {
                (1, b"Could not find or size META-INF/container.xml")
            }
            XP_BOOK_DOCUMENT_LOG_CONTAINER_READ => (1, b"Could not read META-INF/container.xml"),
            XP_BOOK_DOCUMENT_LOG_CONTAINER_ROOT => {
                (1, b"Could not find valid rootfile in container.xml")
            }
            XP_BOOK_DOCUMENT_LOG_FIND_OPF => (1, b"Could not find content.opf in zip"),
            XP_BOOK_DOCUMENT_LOG_OPF_SIZE => (1, b"Could not get size of content.opf"),
            XP_BOOK_DOCUMENT_LOG_OPF_SETUP => (1, b"Could not setup content.opf parser"),
            XP_BOOK_DOCUMENT_LOG_OPF_READ => (1, b"Could not read content.opf"),
            XP_BOOK_DOCUMENT_LOG_NCX_SIZE => (1, b"Could not get size of toc ncx file"),
            XP_BOOK_DOCUMENT_LOG_NCX_SETUP => (1, b"Could not setup toc ncx parser"),
            XP_BOOK_DOCUMENT_LOG_NCX_READ => (1, b"Could not read toc ncx file"),
            XP_BOOK_DOCUMENT_LOG_NAV_SIZE => (1, b"Could not get size of toc nav file"),
            XP_BOOK_DOCUMENT_LOG_NAV_SETUP => (1, b"Could not setup toc nav parser"),
            XP_BOOK_DOCUMENT_LOG_NAV_READ => (1, b"Could not read toc nav file"),
            _ if !crate::app::epub::logging::compiled(0) => return,
            XP_BOOK_DOCUMENT_LOG_PARSING_OPF => (0, b"Parsing content.opf: "),
            XP_BOOK_DOCUMENT_LOG_METADATA_PARSED => (0, b"Successfully parsed package metadata"),
            XP_BOOK_DOCUMENT_LOG_GUIDE_FALLBACK => {
                (0, b"No cover from metadata, trying guide cover page: ")
            }
            XP_BOOK_DOCUMENT_LOG_GUIDE_FOUND => (0, b"Found cover image from guide: "),
            XP_BOOK_DOCUMENT_LOG_OPF_PARSED => (0, b"Successfully parsed content.opf"),
            XP_BOOK_DOCUMENT_LOG_NO_NCX => (0, b"No ncx file specified"),
            XP_BOOK_DOCUMENT_LOG_PARSING_NCX => (0, b"Parsing toc ncx file: "),
            XP_BOOK_DOCUMENT_LOG_NO_NAV => (0, b"No nav file specified"),
            XP_BOOK_DOCUMENT_LOG_PARSING_NAV => (0, b"Parsing toc nav file: "),
            XP_BOOK_DOCUMENT_LOG_NCX_PARSED => (0, b"Parsed TOC items"),
            XP_BOOK_DOCUMENT_LOG_NAV_PARSED => (0, b"Parsed TOC nav items"),
            _ => return,
        };
        let path = match event {
            XP_BOOK_DOCUMENT_LOG_PARSING_OPF => self.opf_path.bytes(),
            XP_BOOK_DOCUMENT_LOG_PARSING_NCX => self.paths.ncx.bytes(),
            XP_BOOK_DOCUMENT_LOG_PARSING_NAV => self.paths.nav.bytes(),
            XP_BOOK_DOCUMENT_LOG_GUIDE_FALLBACK => self
                .parser
                .as_ref()
                .map_or(&[][..], |parser| parser.value(opf::GUIDE)),
            XP_BOOK_DOCUMENT_LOG_GUIDE_FOUND => &self.metadata.cover,
            _ => &[],
        };
        let path = &path[..path
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(path.len())];
        log::with_bytes(
            self.items.leaves,
            level,
            b"EBP",
            &[message, path],
            format_args!(""),
        );
    }
}
