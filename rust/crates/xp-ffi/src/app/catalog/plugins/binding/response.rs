#![forbid(unsafe_code)]
use super::*;
use crate::json::Value;
use xp_core::json::reader::MAX_DEPTH;

fn stream(
    file: &mut impl Reader,
    chunk: usize,
    mut feed: impl FnMut(&[u8]) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut buffer = Bytes::new();
    buffer.try_reserve_exact(chunk)?;
    buffer.resize(chunk, 0);
    loop {
        match file.read(&mut buffer) {
            0 => return Ok(()),
            n if n > 0 && n as usize <= chunk => feed(&buffer[..n as usize])?,
            _ => return Err(Error::Invalid),
        }
    }
}

// Construct before open. Every pass owns its parser, file and byte buffer.
// A read failure returns immediately without feeding a synthetic EOF.
fn pass<C: Hal>(
    io: &mut C,
    items: &[u8],
    fields: [&[u8]; 6],
    files: &[u8],
    mut consume: impl FnMut(&mut C, usize, json::Row),
) -> Result<(), Error> {
    let mut index = 0;
    let host = core::cell::RefCell::new(io);
    let mut parser = json::List::new(
        json::Paths {
            items,
            fields,
            files,
        },
        CAPTURE_BUDGET,
        |row| {
            consume(*host.borrow_mut(), index, row);
            index += 1;
            Ok(())
        },
    )?;
    let mut file = host.borrow_mut().open(RESPONSE).ok_or(Error::Invalid)?;
    stream(&mut file, 1024, |bytes| parser.write(bytes))?;
    parser.finish()
}

fn xml_list(
    doc: &Document,
    vars: &ContextVars,
    io: &mut impl Hal,
    rows: &mut Vec<ItemRow>,
) -> Result<bool, Error> {
    rows.clear();
    let mut extensions = Vec::new();
    extensions.try_reserve_exact(doc.extensions.len())?;
    extensions.extend(doc.extensions.iter().map(Vec::as_slice));
    let [title, author, id, url, ..] = &doc.fields;
    let options = xml::Options {
        item: &doc.item,
        container: &doc.container,
        selectors: [url, title, author, id],
        request: &vars.nav.xml_path,
        skip_self: doc.skip_self,
        resolve_urls: doc.resolve_urls,
        extensions: &extensions,
    };
    let mut parser = xml::List::new(options, CAPTURE_BUDGET, |r| {
        if rows.len() == rows.capacity() {
            let count = doc.page_size.max(rows.capacity() * 2).min(200);
            rows.try_reserve_exact(count - rows.len())?;
        }
        let row = json::Row {
            fields: [r.title, r.author, r.id, r.url, Bytes::new(), Bytes::new()],
            files: Vec::new(),
        };
        rows.push(ItemRow {
            row,
            directory: r.directory,
            status: Badge::None,
        });
        Ok(())
    })?;
    let mut file = io.open(RESPONSE).ok_or(Error::Invalid)?;
    stream(&mut file, 2048, |bytes| parser.write(bytes))?;
    parser.finish()?;
    rows.sort_unstable_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| compare(&a.row.fields[0], &b.row.fields[0]))
    });
    Ok(false)
}

fn installed(io: &mut impl Hal, id: &[u8]) -> Option<Bytes> {
    let dir = find(io, id)?;
    let Some(path) = join(&[&dir, b"/manifest.json"]) else {
        io.memory();
        return None;
    };
    let raw = io.read(&path, 8192)?;
    Some(
        Value::parse(&raw, MAX_DEPTH)
            .ok()
            .and_then(|v| match decoded(v.member(b"version"), b"") {
                Err(true) => {
                    io.memory();
                    None
                }
                version => version.ok(),
            })
            .unwrap_or_default(),
    )
}
fn badge(io: &mut impl Hal, row: &json::Row) -> Badge {
    let [_, _, id, _, version, _] = &row.fields;
    if id.is_empty() {
        return Badge::None;
    }
    match installed(io, id) {
        Some(old) if newer(version, &old) => Badge::Update,
        Some(_) => Badge::Installed,
        None if !version.is_empty() => Badge::Available,
        None => Badge::None,
    }
}

fn updates(
    doc: &Document,
    ctx: &ContextVars,
    io: &mut impl Hal,
    rows: &mut Vec<ItemRow>,
    start: usize,
) -> Result<bool, Error> {
    let [title, _, id, _, version, _] = &doc.fields;
    let [family, min, requires] = &doc.compatibility;
    let ranking: [&[u8]; 6] = [title, family, id, requires, version, min];
    let eligible = |r: &json::Row| {
        let [title, family, _, requires, _, min] = &r.fields;
        !title.is_empty() && ctx.identity.compatible(family, min, requires)
    };
    let update =
        |io: &mut _, r: &json::Row| !r.fields[4].is_empty() && badge(io, r) == Badge::Update;
    let (mut total, mut count) = (0usize, 0);
    pass(io, &doc.items, ranking, b"", |io, _, r| {
        if eligible(&r) {
            total += 1;
            count += usize::from(update(io, &r))
        }
    })?;
    rows.clear();
    let visible = doc.page_size.min(total.saturating_sub(start));
    if visible == 0 {
        return Ok(false);
    }
    // Record only the page, in source order. Reject duplicate display slots
    // if the installation state changed between the count and choice passes.
    let mut chosen = [(0usize, 0usize); 16];
    let (mut used, mut n, mut changed, mut other) = (0u32, 0, 0, 0);
    let mut consistent = true;
    pass(io, &doc.items, ranking, b"", |io, i, r| {
        if !eligible(&r) {
            return;
        }
        let rank = if update(io, &r) {
            changed += 1;
            changed - 1
        } else {
            other += 1;
            count + other - 1
        };
        if rank < start || rank >= start + visible {
            return;
        }
        let slot = rank - start;
        if used & (1 << slot) != 0 {
            consistent = false;
            return;
        }
        used |= 1 << slot;
        chosen[n] = (i, slot);
        n += 1;
    })?;
    if !consistent || n != visible || changed + other != total {
        return Err(Error::Invalid);
    }
    rows.try_reserve_exact(visible)?;
    rows.resize_with(visible, Default::default);
    let mut next = 0;
    pass(
        io,
        &doc.items,
        doc.fields.each_ref().map(Vec::as_slice),
        &doc.files,
        |_, i, row| {
            if next < n && chosen[next].0 == i {
                rows[chosen[next].1].row = row;
                next += 1
            }
        },
    )?;
    if next != n {
        return Err(Error::Invalid);
    }
    Ok(total > start + visible)
}

pub(super) fn parse(
    doc: &Document,
    ctx: &ContextVars,
    io: &mut impl Hal,
    rows: &mut Vec<ItemRow>,
) -> Result<bool, Error> {
    if doc.xml {
        return xml_list(doc, ctx, io, rows);
    }
    let paging = doc.paging(&ctx.nav);
    let local = matches!(paging, Paging::Static);
    let start = if local {
        (ctx.nav.page.max(1) as usize - 1) * doc.page_size
    } else {
        0
    };
    let track = !doc.fields[4].is_empty();
    let more = if local && track {
        updates(doc, ctx, io, rows, start)?
    } else {
        let mut window = Window {
            start,
            limit: doc.page_size,
            seen: 0,
            more: 0,
        };
        let filter = doc.compatibility.iter().any(|p| !p.is_empty());
        let mut selected = [0; 16];
        let mut n = 0;
        if filter {
            let [family, min, requires] = &doc.compatibility;
            pass(
                io,
                &doc.items,
                [&doc.fields[0], family, min, requires, b"", b""],
                b"",
                |_, i, r| {
                    let [title, fam, api, caps, ..] = &r.fields;
                    let shown = !title.is_empty() && ctx.identity.compatible(fam, api, caps);
                    if window.take(!local || shown) && shown {
                        selected[n] = i;
                        n += 1
                    }
                },
            )?;
        }
        rows.clear();
        rows.try_reserve_exact(doc.page_size + 1)?;
        let mut next = 0;
        pass(
            io,
            &doc.items,
            doc.fields.each_ref().map(Vec::as_slice),
            &doc.files,
            |_, i, row| {
                let shown = !row.fields[0].is_empty();
                if filter {
                    if next == n || selected[next] != i {
                        return;
                    }
                    next += 1;
                } else if !window.take(!local || shown) {
                    return;
                }
                if shown {
                    rows.push(ItemRow {
                        row,
                        ..Default::default()
                    })
                }
            },
        )?;
        window.more != 0
            || (matches!(paging, Paging::Sized) && window.seen >= start + doc.page_size)
    };
    if track {
        for item in rows {
            item.status = badge(io, &item.row)
        }
    }
    Ok(more)
}

#[derive(Default)]
pub(super) struct Details {
    pub author: Bytes,
    pub description: Bytes,
    pub repository: Bytes,
    pub html: bool,
    pub found: bool,
}
impl<C: Hal> Binding<'_, C> {
    pub(super) fn details(&mut self, index: usize) -> Option<Details> {
        let doc = self.doc.as_ref()?;
        let [title, author, id, url, version, _] = &self.rows.get(index)?.row.fields;
        let [t, _, i, _, v, _] = &doc.fields;
        let [by, description, repository, page, format] = &doc.details;
        let target = |r: &json::Row| {
            if id.is_empty() {
                r.fields[0] == *title && (version.is_empty() || r.fields[4] == *version)
            } else {
                r.fields[2] == *id
            }
        };
        let mut details = Details::default();
        let mut metadata = false;
        let first = pass(
            &mut self.io,
            &doc.items,
            [t, by, i, description, v, repository],
            b"",
            |_, _, r| {
                if !metadata && target(&r) {
                    let [_, a, _, d, _, repo] = r.fields;
                    details.author = a;
                    details.description = d;
                    details.repository = repo;
                    metadata = true;
                }
            },
        );
        let memory = |pass: &Result<(), Error>| {
            if *pass == Err(Error::Allocation) {
                self.vars.memory.set(true)
            }
        };
        memory(&first);
        details.found = first.is_ok() && metadata;
        if page.is_empty() {
            return Some(details);
        }
        let mut source = None;
        let second = pass(
            &mut self.io,
            &doc.items,
            [t, b"", i, page, v, format],
            b"",
            |_, _, r| {
                if source.is_none() && target(&r) {
                    let [_, _, _, u, _, f] = r.fields;
                    source = Some((u, f))
                }
            },
        );
        memory(&second);
        details.found |= second.is_ok() && source.is_some();
        if let Some((path, format)) = source.filter(|(p, _)| !p.is_empty()) {
            let url = doc.details_url(&self.vars, [id, title, author, url], &path)?;
            let req = Spec {
                url,
                method: self.vars.join(&[b"GET"])?,
                ..Default::default()
            };
            let (status, body) = self.io.request(&req, 24576, None);
            if (200..300).contains(&status)
                && !body.is_empty()
                && body.len() <= 24576
                && matches!(format.as_slice(), b"" | b"text" | b"html")
            {
                details.description = body;
                details.html = format == b"html";
            }
        }
        Some(details)
    }
}
