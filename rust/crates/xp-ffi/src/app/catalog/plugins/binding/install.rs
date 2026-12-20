use super::*;
use xp_core::json::reader;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Failure {
    File,
    Http(i32),
    // A file transfer result (HttpDownloader numbers) and lastDownloadStatus.
    Transfer(u32, i32),
    TooLarge,
    #[cfg_attr(not(test), allow(dead_code))] // The host transport's cancel.
    Cancelled,
    Reparse,
}
use Failure::*;

#[cfg(test)]
const HUB: &[u8] = b"/.crosspoint/plugins/pluginhub";
#[cfg(test)]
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
#[cfg(test)]
fn staged(file: &str) -> Bytes {
    [HUB, b"/", file.as_bytes(), b".new"].concat()
}

#[cfg(test)]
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
        let url = self
            .vars
            .join(&[b"https://pluginhub.crosspointreader.com/", file.as_bytes()])
            .ok_or(File)?;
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
        let mut path = vars
            .join(&[if value.starts_with(b"/") { b"" } else { b"/" }, value])
            .ok_or(File)?;
        while path.last() == Some(&b'/') {
            path.pop();
        }
        if path.is_empty() || vars.allowed(&path) {
            return Ok(path);
        }
    }
    vars.join(&[&doc.dest]).ok_or(File)
}

/// httpStatusDetail.
fn status_detail(vars: &ContextVars, status: i32) -> Bytes {
    let mut digits = [0u8; 12];
    let mut n = status.unsigned_abs();
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let sign: &[u8] = if status < 0 { b"-" } else { b"" };
    vars.join(&[b"HTTP ", sign, &digits[at..]])
        .unwrap_or_default()
}
/// httpFailureDetail: the status, plus the reason a JSON answer gives in
/// "error" or "message", cut to 120 bytes on a UTF-8 boundary.
fn failure_detail(vars: &ContextVars, status: i32, body: &[u8]) -> Bytes {
    let mut detail = status_detail(vars, status);
    let Ok(doc) = crate::json::Value::parse(body, reader::MAX_DEPTH) else {
        return detail;
    };
    let mut field = doc.member(b"error");
    if field.kind != reader::Kind::String || field.bytes.len() <= 2 {
        field = doc.member(b"message");
    }
    if field.kind != reader::Kind::String {
        return detail;
    }
    let mut reason = Bytes::new();
    if field
        .text(|part| {
            vars.reserve(reason.try_reserve(part.len()))
                .ok_or(reader::Error::Sink)?;
            reason.extend_from_slice(part);
            Ok(())
        })
        .is_err()
    {
        return detail;
    }
    let mut len = reason.len();
    if len > 120 {
        len = 120;
        while len > 0 && reason[len] & 0xC0 == 0x80 {
            len -= 1;
        }
    }
    if len > 0 && vars.reserve(detail.try_reserve(2 + len)).is_some() {
        detail.extend_from_slice(b": ");
        detail.extend_from_slice(&reason[..len]);
    }
    detail
}

fn item(r: &json::Row) -> Item<'_> {
    let [title, author, id, url, ..] = &r.fields;
    [id, title, author, url]
}
fn escape(vars: &ContextVars, raw: &[u8]) -> Result<Bytes, Failure> {
    let mut out = Bytes::new();
    let n = cost(raw);
    if n > WIRE {
        return Err(TooLarge);
    }
    vars.reserve(out.try_reserve_exact(n)).ok_or(File)?;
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
        self.after_row(visit, state, result, &id)
    }

    /// The catalog's afterDownload and publishMore, out of line from the
    /// transfer path.
    #[inline(never)]
    fn after_row(
        &mut self,
        visit: &Plugins,
        state: &mut State,
        result: Result<(), Failure>,
        id: &[u8],
    ) -> Result<(), Failure> {
        if !visit.after_download(state, self, result.is_ok(), id) {
            return Err(Reparse);
        }
        self.publish_more(state);
        result
    }

    /// pluginNameFromManifestPath: the open catalog's folder name.
    fn plugin(&self) -> Bytes {
        self.active
            .and_then(|i| self.entries.get(i))
            .and_then(|e| self.vars.join(&[&e.name]))
            .unwrap_or_default()
    }

    /// noteFileFailure: the file GET's error status, when the server sent one.
    fn note(&mut self, failure: Failure) {
        if let Transfer(_, status) = failure {
            if status > 0 && !(200..300).contains(&status) {
                self.detail = status_detail(&self.vars, status);
            }
        }
    }

    /// The bundle's directory, created when missing.
    #[inline(never)]
    fn plan_bundle(&mut self, row: &json::Row) -> Result<Bytes, Failure> {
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
            .or_else(|| self.vars.join(&[&root, b"/", &sub]))
            .ok_or(File)?;
        if self.io.exists(&dir) {
            if !self.io.directory(&dir) {
                return Err(File);
            }
        } else if !self.io.mkdir(&dir) {
            return Err(File);
        }
        Ok(dir)
    }

    #[inline(never)]
    pub(super) fn bundle(&mut self, row: &json::Row) -> Result<(), Failure> {
        let dir = self.plan_bundle(row)?;
        let base = &row.fields[5];
        let sep: &[u8] = if base.is_empty() || base.ends_with(b"/") {
            b""
        } else {
            b"/"
        };
        let mut done = Vec::new();
        let mut stage = |this: &mut Self| {
            this.vars
                .reserve(done.try_reserve_exact(row.files.len()))
                .ok_or(File)?;
            for name in &row.files {
                let rel = &name[name.iter().take_while(|&&c| c == b'/').count()..];
                if cost(base) + sep.len() + cost(rel) > WIRE {
                    return Err(TooLarge);
                }
                let path = this.vars.join(&[&dir, b"/", rel]).ok_or(File)?;
                if rel.is_empty() || !this.vars.allowed(&path) {
                    return Err(File);
                }
                let parent = &path[..path.iter().rposition(|&v| v == b'/').ok_or(File)?];
                if !this.io.exists(parent) {
                    this.io.mkdir(parent);
                }
                let url = escape(&this.vars, &this.vars.join(&[base, sep, rel]).ok_or(File)?)?;
                let staged = this.vars.join(&[&path, b".new"]).ok_or(File)?;
                // No transfer after a step ran out of memory.
                if this.out_of_memory() {
                    return Err(File);
                }
                if let Err(e) = this.io.install_file(&get(url), &staged) {
                    this.note(e);
                    return Err(e);
                }
                done.push(staged);
            }
            Ok(())
        };
        if let Err(e) = stage(self) {
            for path in &done {
                self.io.remove(path);
            }
            self.io.rmdir(&dir, false);
            return Err(e);
        }
        self.finish_bundle(row, &done)
    }

    /// Commit the staged files, emit book_downloaded and rescan subscriptions.
    #[inline(never)]
    fn finish_bundle(&mut self, row: &json::Row, done: &[Bytes]) -> Result<(), Failure> {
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
                .downloaded(&self.plugin(), &first[..first.len() - 4], &row.fields[0]);
        }
        let mut entries = scan(&mut self.io);
        let table = self.io.table();
        subscribe(&mut entries, &mut self.io, unsafe { &mut *table });
        Ok(())
    }

    #[inline(never)]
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
            if status > 0 {
                self.detail = failure_detail(&self.vars, status, &body);
            }
            return Err(Http(status));
        }
        unreachable!()
    }

    // The file GETs run under book and bundle. Their planning, sign-in retry
    // and finishing steps stay out of line so those locals are not on the
    // stack during a transfer; the steps run in the same order as before.
    #[inline(never)]
    pub(super) fn book(&mut self, row: &json::Row) -> Result<(), Failure> {
        let (mut file, headers, dest) = self.plan_book(row)?;
        let mut result = self.io.install_file(&file, &dest);
        if let (true, Err(Transfer(4, status))) = (headers, result) {
            let frozen = core::mem::take(&mut file.spec.url);
            drop(file);
            file = self.retry_book(row, &frozen, status)?;
            result = self.io.install_file(&file, &dest);
        }
        if let Err(e) = result {
            self.note(e);
            return Err(e);
        }
        drop(file);
        self.finish_book(row, &dest);
        Ok(())
    }

    /// The file request and its destination; `headers` is true when a 401 on
    /// the file GET may sign in once and retry.
    #[inline(never)]
    fn plan_book(&mut self, row: &json::Row) -> Result<(RequestBytes, bool, Bytes), Failure> {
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
        let dest = self.vars.join(&[&dir, b"/", &name]).ok_or(File)?;
        if !self.vars.allowed(&dest) {
            return Err(File);
        }
        file.spec.url = escape(&self.vars, &file.spec.url)?;
        // A destination check that ran out of memory must not send the book
        // elsewhere.
        if self.out_of_memory() {
            return Err(File);
        }
        Ok((file, headers && doc.password, dest))
    }

    /// Sign in once after a 401 on the file GET and rebuild the request.
    #[inline(never)]
    fn retry_book(
        &mut self,
        row: &json::Row,
        frozen: &[u8],
        status: i32,
    ) -> Result<RequestBytes, Failure> {
        let doc = self.doc.as_ref().ok_or(File)?;
        doc.authorize(&mut self.vars, &mut self.io, Some(status))
            .map_err(|s| {
                if s == REFUSED {
                    TooLarge
                } else {
                    Transfer(4, status)
                }
            })?;
        let mut file = doc
            .variables(&self.vars, Some(item(row)))
            .build(
                &doc.download,
                b"",
                (frozen, b""),
                None,
                true,
                Some((&doc.user, &doc.pass)),
            )
            .ok_or(TooLarge)?;
        file.spec.method = b"GET".to_vec();
        Ok(file)
    }

    /// Clear the book cache, write the sidecar and emit book_downloaded.
    #[inline(never)]
    fn finish_book(&mut self, row: &json::Row, dest: &[u8]) {
        self.io.clear_book(dest);
        let Some(doc) = self.doc.as_ref() else {
            return;
        };
        if !doc.sidecar_path.is_empty() && !doc.sidecar_body.is_empty() {
            let hash = self.io.digest(dest);
            let vars = doc.variables(&self.vars, Some(item(row)));
            if let Some(path) = vars
                .sidecar(&doc.sidecar_path, &hash, dest)
                .filter(|p| self.vars.allowed(p))
            {
                if let Some(body) = vars.sidecar(&doc.sidecar_body, &hash, dest) {
                    self.io.write(&path, &body);
                }
            }
        }
        self.io.downloaded(&self.plugin(), dest, &row.fields[0]);
    }
}
