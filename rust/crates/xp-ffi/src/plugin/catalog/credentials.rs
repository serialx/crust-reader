//! Synchronous host descriptors for L8. Native builds lend native strings
//! instead. These adapters must stay in the owner fixture.
use super::*;
use crate::http_transfer::{Leaves, RadioLeaves};
use alloc::string::ToString;
use core::ptr::{addr_of_mut, null};

pub trait FilesIo {
    fn read(&mut self, path: &[u8], limit: usize) -> Option<Bytes>;
    fn write(&mut self, path: &[u8], data: &[u8]) -> bool;
    /// Note an allocation failure of a file step (ContextVars::memory for
    /// the HAL); the step still returns its failure value.
    fn memory(&self) {}
    /// `memory` was called since the binding last took the note.
    fn out_of_memory(&self) -> bool {
        false
    }
}

// First field has the same address as File, so Files::view can read both
// file names and output strings. Only read/write receive a File pointer.
#[repr(C)]
struct File<C> {
    name: Bytes,
    io: *mut C,
}

unsafe extern "C" fn view(p: *const c_void) -> Span {
    Span::new(&*p.cast::<Bytes>())
}
unsafe extern "C" fn scratch(p: Context, n: usize) -> *mut u8 {
    let v = &mut *p.cast::<Bytes>();
    v.resize(n, 0);
    v.as_mut_ptr()
}
unsafe extern "C" fn release(p: Context) {
    *p.cast::<Bytes>() = Bytes::new()
}
unsafe extern "C" fn denied(_: *const c_void) {}
unsafe extern "C" fn append(p: Context, s: *const u8, n: usize) {
    if n != 0 {
        (*p.cast::<Bytes>()).extend_from_slice(core::slice::from_raw_parts(s, n))
    }
}
unsafe extern "C" fn number(p: Context, n: i64) {
    *p.cast::<Bytes>() = n.to_string().into_bytes()
}
unsafe extern "C" fn read<C: FilesIo>(p: *const c_void, out: Context) -> Span {
    let f = &*p.cast::<File<C>>();
    let v = &mut *out.cast::<Bytes>();
    *v = (*f.io)
        .read(&f.name, 2048)
        .filter(|s| s.len() <= 2048)
        .unwrap_or_default();
    Span::new(v)
}
unsafe extern "C" fn write<C: FilesIo>(p: *const c_void, bytes: Span) -> usize {
    let f = &*p.cast::<File<C>>();
    if (*f.io).write(&f.name, bytes.bytes()) {
        bytes.len
    } else {
        0
    }
}
fn files<C: FilesIo>() -> Files {
    Files {
        view,
        scratch,
        release,
        denied,
        append,
        number,
        write: write::<C>,
    }
}

struct Grant<'a, 'b, C> {
    vars: *mut ContextVars<'b>,
    doc: &'a Document,
    io: *mut C,
    request: Option<Spec>,
    reply: Bytes,
    minted: *mut Bytes,
    refused: bool,
    leaves: &'a Leaves,
}

unsafe extern "C" fn clear<C>(p: Context, token: bool) {
    let vars = &mut (*(*p.cast::<Grant<'_, '_, C>>()).vars).credentials;
    if token {
        vars.token.clear()
    } else {
        vars.config.clear()
    }
}
unsafe extern "C" fn fields<C>(p: Context, _: bool, n: usize) -> Context {
    let pairs = &mut (*(*p.cast::<Grant<'_, '_, C>>()).vars).credentials.config;
    pairs.reserve(n);
    core::ptr::from_mut(pairs).cast()
}
unsafe extern "C" fn field(p: Context, key: bool) -> Context {
    let pairs = &mut *p.cast::<Fields>();
    if key {
        pairs.push(Default::default())
    }
    let (k, v) = pairs.last_mut().unwrap();
    core::ptr::from_mut(if key { k } else { v }).cast()
}

unsafe extern "C" fn prepare<C: Client + FilesIo>(
    p: Context,
    _: Context,
    out: *mut Transport,
) -> bool {
    let g = &mut *p.cast::<Grant<'_, '_, C>>();
    // No grant request after a step ran out of memory (a token read that
    // failed is not a missing token); the screen shows the memory error.
    if (*g.io).out_of_memory() || (*g.vars).memory.get() {
        return false;
    }
    g.request = g.doc.expand(&*g.vars, &g.doc.auth, None, None);
    if g.request.is_none() {
        g.refused = true;
        return false;
    }
    out.write(Transport {
        leaves: g.leaves,
        ctx: p,
        send: send::<C>,
        close,
        token_path: Span::new(&g.doc.grant_path),
    });
    true
}
unsafe extern "C" fn send<C: Client>(
    p: Context,
    receive: unsafe extern "C" fn(usize, usize, usize, *mut usize) -> bool,
    out: *mut Response,
) -> bool {
    let g = &mut *p.cast::<Grant<'_, '_, C>>();
    let (status, body) = (*g.io).request(g.request.as_ref().unwrap(), 8192, None);
    g.reply = body;
    out.write(Response {
        body: Span::new(&g.reply),
        status,
        failed: !receive(0, g.reply.len(), 8192, &mut 0),
        complete: status >= 0,
    });
    true
}
unsafe extern "C" fn close(_: Context, _: *const Response) {}
unsafe extern "C" fn finish<C>(p: Context, _: Context) {
    let g = &mut *p.cast::<Grant<'_, '_, C>>();
    g.request = None;
    g.reply = Bytes::new();
}
unsafe extern "C" fn adopt<C>(p: Context) {
    let g = &mut *p.cast::<Grant<'_, '_, C>>();
    (*g.vars).credentials.token = core::mem::take(&mut *g.minted);
}
unsafe extern "C" fn get(p: *mut i32) -> i32 {
    p.write(0);
    0
}
unsafe extern "C" fn set(_: i32) -> i32 {
    0
}

impl Document {
    pub fn save<C: FilesIo>(&self, io: &mut C, value: &[u8]) -> bool {
        let Some(name) = join(&[&self.token_file]) else {
            io.memory();
            return false;
        };
        let file = File {
            name,
            io: io as *mut C,
        };
        let mut buf = Bytes::new();
        let saved = unsafe {
            xp_plugin_save_token(
                &files::<C>(),
                addr_of_mut!(buf).cast(),
                core::ptr::from_ref(&file).cast(),
                Span::new(&self.token_path),
                Span::new(value),
            )
        };
        if saved == TokenSave::Memory {
            io.memory();
        }
        saved == TokenSave::Saved
    }

    pub fn authorize<C: Client + FilesIo>(
        &self,
        vars: &mut ContextVars,
        io: &mut C,
        previous: Option<i32>,
    ) -> Result<(), i32> {
        let io = io as *mut C;
        let path = |s: &[u8]| {
            Ok::<_, i32>(File {
                name: vars.join(&[s]).ok_or(-1)?,
                io,
            })
        };
        let config = path(&self.config_file)?;
        let file = path(&self.token_file)?;
        let mut buf = Bytes::new();
        let mut minted = Bytes::new();
        let vars = core::ptr::from_mut(vars);
        let token = unsafe { addr_of_mut!((*vars).credentials.token) };
        let mut g = Grant {
            vars,
            doc: self,
            io,
            request: None,
            reply: Bytes::new(),
            minted: addr_of_mut!(minted),
            refused: false,
            leaves: &Leaves {
                sdk: null(),
                file: null(),
                text: null(),
                radio: &RadioLeaves {
                    get_ps: get,
                    set_ps: set,
                },
                diagnostics: null(),
            },
        };
        // All loans end on return. L8 accesses only one field at a time.
        // No SDK or diagnostics entry is reached by the scripted send/guard.
        let ctx = addr_of_mut!(g).cast();
        let files = files::<C>();
        let input = Inputs {
            files: &files,
            buffer: addr_of_mut!(buf).cast(),
            token_file: core::ptr::from_ref(&file).cast(),
            config_file: core::ptr::from_ref(&config).cast(),
            token_path: Span::new(&self.token_path),
            token: token.cast(),
        };
        let auth = CatalogAuth {
            ctx,
            minted: g.minted.cast(),
            read: read::<C>,
            clear: clear::<C>,
            fields: fields::<C>,
            field,
            prepare: prepare::<C>,
            release: finish::<C>,
            adopt: adopt::<C>,
        };
        let result = unsafe {
            catalog_credentials(
                &input,
                &auth,
                self.password,
                previous.as_ref().map_or(null(), core::ptr::from_ref),
            )
        };
        if result == Ok(true) {
            Ok(())
        } else if result.is_err() {
            // A new token whose document could not be allocated: the grant
            // succeeded, but nothing was saved (STR_MEMORY_ERROR).
            unsafe { (*io).memory() };
            Err(previous.unwrap_or(-1))
        } else if g.refused {
            Err(REFUSED)
        } else {
            Err(previous.unwrap_or(-1))
        }
    }
}
