use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Failure {
    File,
    Http(i32),
    TooLarge,
    Cancelled,
    Reparse,
}
use Failure::*;

const HUB: &[u8] = b"/.crosspoint/plugins/pluginhub";
const MARKER: &[u8] = b"/.crosspoint/plugins/pluginhub/.installing";

fn get(url: Bytes) -> RequestBytes {
    RequestBytes {
        spec: Spec {
            url,
            method: b"GET".to_vec(),
            ..Default::default()
        },
        basic: None,
    }
}
fn staged(file: &str) -> Bytes {
    [HUB, b"/", file.as_bytes(), b".new"].concat()
}

impl<C: Hal> Hub for Binding<'_, C> {
    type Failure = Failure;
    fn prepare_directories(&mut self) -> Result<bool, Failure> {
        for p in [&b"/.crosspoint"[..], b"/.crosspoint/plugins", HUB] {
            let existed = self.io.exists(p);
            if !existed && !self.io.mkdir(p) {
                return Err(File);
            }
            if p == HUB {
                return Ok(existed);
            }
        }
        unreachable!()
    }
    fn remove_staged(&mut self, file: &str) {
        self.io.remove(&staged(file));
    }
    fn download(&mut self, file: &str) -> Result<(), Failure> {
        let url =
            join(&[b"https://pluginhub.crosspointreader.com/", file.as_bytes()]).ok_or(File)?;
        self.io.install_file(&get(url), &staged(file))
    }
    fn remove_directory(&mut self) {
        self.io.rmdir(HUB, false);
    }
    fn marker(&mut self, write: bool) -> Result<(), Failure> {
        let ok = if write {
            self.io.write(MARKER, b"installing")
        } else {
            self.io.remove(MARKER)
        };
        ok.then_some(()).ok_or(File)
    }
    fn replace(&mut self, file: &str) -> Result<(), Failure> {
        let s = staged(file);
        self.io
            .replace(&s, &s[..s.len() - 4])
            .then_some(())
            .ok_or(File)
    }
}

fn dest(doc: &Document, vars: &ContextVars) -> Result<Bytes, Failure> {
    for (key, value) in &vars.credentials.config {
        if key != b"dest_dir" || value.is_empty() {
            continue;
        }
        let mut path =
            join(&[if value.starts_with(b"/") { b"" } else { b"/" }, value]).ok_or(File)?;
        while path.last() == Some(&b'/') {
            path.pop();
        }
        if path.is_empty() || allowed(&path) {
            return Ok(path);
        }
    }
    join(&[&doc.dest]).ok_or(File)
}

fn item(r: &json::Row) -> Item<'_> {
    let [title, author, id, url, ..] = &r.fields;
    [id, title, author, url]
}
fn escape(raw: &[u8]) -> Result<Bytes, Failure> {
    let mut out = Bytes::new();
    let n = cost(raw);
    if n > WIRE {
        return Err(TooLarge);
    }
    out.try_reserve_exact(n).map_err(|_| File)?;
    for &c in raw {
        if (33..127).contains(&c) {
            out.push(c)
        } else {
            let hex = b"0123456789ABCDEF";
            out.extend_from_slice(&[b'%', hex[(c >> 4) as usize], hex[(c & 15) as usize]]);
        }
    }
    Ok(out)
}

impl<C: Hal> Binding<'_, C> {
    pub(super) fn download_row(
        &mut self,
        visit: &Plugins,
        state: &mut State,
        index: usize,
    ) -> Result<(), Failure> {
        if index >= self.rows.len() {
            return Err(File);
        }
        let mut row = self.rows.swap_remove(index).row;
        self.rows = Vec::new();
        let doc = self.doc.as_ref().ok_or(File)?;
        let result = if !doc.files.is_empty() && !row.files.is_empty() {
            self.bundle(&row)
        } else {
            self.book(&row)
        };
        let id = core::mem::take(&mut row.fields[2]);
        drop(row);
        if !visit.after_download(state, self, result.is_ok(), &id) {
            return Err(Reparse);
        }
        self.publish_more(state);
        result
    }

    pub(super) fn bundle(&mut self, row: &json::Row) -> Result<(), Failure> {
        self.release_session();
        let doc = self.doc.as_ref().ok_or(File)?;
        let sub = doc
            .variables(&self.vars, Some(item(row)))
            .expand(b"", &doc.subdir, false, usize::MAX, None)
            .ok_or(Http(-1))?;
        if sub.is_empty()
            || sub == b"."
            || sub.windows(2).any(|w| w == b"..")
            || sub.contains(&b'\\')
            || sub[0] == b'/'
        {
            return Err(File);
        }
        let mut root = dest(doc, &self.vars)?;
        while root.last() == Some(&b'/') {
            root.pop();
        }
        let installed = if reuse(&root, &sub) {
            find(&mut self.io, &sub)
        } else {
            None
        };
        let dir = installed
            .or_else(|| join(&[&root, b"/", &sub]))
            .ok_or(File)?;
        if self.io.exists(&dir) {
            if !self.io.directory(&dir) {
                return Err(File);
            }
        } else if !self.io.mkdir(&dir) {
            return Err(File);
        }
        let base = &row.fields[5];
        let sep: &[u8] = if base.is_empty() || base.ends_with(b"/") {
            b""
        } else {
            b"/"
        };
        let mut done = Vec::new();
        let mut stage = || {
            done.try_reserve_exact(row.files.len()).map_err(|_| File)?;
            for name in &row.files {
                let rel = &name[name.iter().take_while(|&&c| c == b'/').count()..];
                if cost(base) + sep.len() + cost(rel) > WIRE {
                    return Err(TooLarge);
                }
                let path = join(&[&dir, b"/", rel]).ok_or(File)?;
                if rel.is_empty() || !allowed(&path) {
                    return Err(File);
                }
                let parent = &path[..path.iter().rposition(|&v| v == b'/').ok_or(File)?];
                if !self.io.exists(parent) {
                    self.io.mkdir(parent);
                }
                let url = escape(&join(&[base, sep, rel]).ok_or(File)?)?;
                let staged = join(&[&path, b".new"]).ok_or(File)?;
                self.io.install_file(&get(url), &staged)?;
                done.push(staged);
            }
            Ok(())
        };
        if let Err(e) = stage() {
            for path in &done {
                self.io.remove(path);
            }
            self.io.rmdir(&dir, false);
            return Err(e);
        }
        for (i, path) in done.iter().enumerate() {
            if !self.io.replace(path, &path[..path.len() - 4]) {
                // Native replacement commits each file independently.
                for rest in &done[i..] {
                    self.io.remove(rest);
                }
                return Err(File);
            }
        }
        if let Some(first) = done.first() {
            self.io
                .downloaded(&first[..first.len() - 4], &row.fields[0]);
        }
        let mut entries = scan(&mut self.io);
        subscribe(&mut entries, &mut self.io, &mut self.table);
        Ok(())
    }

    fn resolve_file(&mut self, row: &json::Row) -> Result<(RequestBytes, bool), Failure> {
        let doc = self.doc.as_ref().ok_or(File)?;
        if doc.url_path.is_empty() {
            self.io.session(None);
            return doc.file(&self.vars, item(row), None).ok_or(TooLarge);
        }
        for attempt in 0..2 {
            let request = doc
                .expand(&self.vars, &doc.download, Some(item(row)), None)
                .ok_or(TooLarge)?;
            let (status, body) = self.io.request(&request, API, None);
            if body.len() > API {
                return Err(Http(-1));
            }
            if (200..300).contains(&status) {
                self.io.session(None);
                let path = answer(&body, &doc.url_path).ok_or(Http(-1))?;
                return doc
                    .file(&self.vars, item(row), Some((&request.url, &path)))
                    .ok_or(TooLarge);
            }
            drop(request);
            if attempt == 0 && matches!(status, 401 | 403) {
                match doc.authorize(&mut self.vars, &mut self.io, Some(status)) {
                    Ok(()) => continue,
                    Err(REFUSED) => return Err(TooLarge),
                    _ => {}
                }
            }
            return Err(Http(status));
        }
        unreachable!()
    }

    fn book(&mut self, row: &json::Row) -> Result<(), Failure> {
        let (mut file, headers) = self.resolve_file(row)?;
        if file.spec.url.is_empty() {
            return Err(File);
        }
        let doc = self.doc.as_ref().ok_or(File)?;
        let mut dir = dest(doc, &self.vars)?;
        if !dir.is_empty() && !self.io.exists(&dir) && !self.io.mkdir(&dir) {
            dir.clear()
        }
        let name = doc
            .variables(&self.vars, Some(item(row)))
            .expand(b"", &doc.filename, false, usize::MAX, None)
            .ok_or(File)?;
        let name = self.io.sanitize(&name);
        if name.is_empty() || name.contains(&b'/') {
            return Err(File);
        }
        let dest = join(&[&dir, b"/", &name]).ok_or(File)?;
        if !allowed(&dest) {
            return Err(File);
        }
        file.spec.url = escape(&file.spec.url)?;
        let result = self.io.install_file(&file, &dest);
        if let (true, Err(Http(status @ (401 | 403)))) = (headers && doc.password, result) {
            let frozen = core::mem::take(&mut file.spec.url);
            drop(file);
            doc.authorize(&mut self.vars, &mut self.io, Some(status))
                .map_err(|s| if s == REFUSED { TooLarge } else { Http(status) })?;
            file = doc
                .variables(&self.vars, Some(item(row)))
                .build(
                    &doc.download,
                    b"",
                    (&frozen, b""),
                    None,
                    true,
                    Some((&doc.user, &doc.pass)),
                )
                .ok_or(TooLarge)?;
            file.spec.method = b"GET".to_vec();
            self.io.install_file(&file, &dest)?;
        } else {
            result?
        }
        drop(file);
        self.io.clear_book(&dest);
        if !doc.sidecar_path.is_empty() && !doc.sidecar_body.is_empty() {
            let hash = self.io.digest(&dest);
            let vars = doc.variables(&self.vars, Some(item(row)));
            if let Some(path) = vars
                .sidecar(&doc.sidecar_path, &hash, &dest)
                .filter(|p| allowed(p))
            {
                if let Some(body) = vars.sidecar(&doc.sidecar_body, &hash, &dest) {
                    self.io.write(&path, &body);
                }
            }
        }
        self.io.downloaded(&dest, &row.fields[0]);
        Ok(())
    }
}
