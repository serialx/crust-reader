//! The browser's credential-bearing steps without the shell screen: the
//! server copy, tokenKey, the client set-up of onEnter, fetchFeed's request
//! with persistTokens, and downloadBook's transfers with the one retry.
//! test/opds_client compiles this file unchanged and compares each step
//! with the native browser code it replaces.
use super::{
    c,
    native::{log, Log},
};
use crate::app::catalog::shell::{Screen, Shell, Transfer};
use crate::app::resources::Text;
use crate::http_transfer::opds::{self as http_opds, Downloads, Http};
use crate::opds::client::{Client, Failure, Server, Tokens};
use crate::opds::{Error, Feed};
use crate::settings::opds::browser as stores;
extern crate alloc;
use alloc::vec::Vec;
use core::ptr;

/// The OpdsServer copy taken at construction, and the strings the client
/// borrows. Boxed so the borrows stay valid while the screen moves.
pub(super) struct Account {
    pub(super) name: Text,
    pub(super) url: Text,
    pub(super) username: Text,
    pub(super) password: Text,
    pub(super) header: [(Text, Text); 2],
    // UrlUtils::buildUrl(server.url, "") or empty.
    pub(super) normalized: Vec<u8>,
    pub(super) language: Vec<u8>,
    // tokenKey(): url, unit separator, username.
    pub(super) key: Vec<u8>,
}

impl Account {
    /// tokenKey(): server.url + '\x1f' + server.username.
    pub(super) fn set_key(&mut self) -> Option<()> {
        let key = &mut self.key;
        let (url, username) = (self.url.bytes(), self.username.bytes());
        key.try_reserve_exact(url.len() + 1 + username.len()).ok()?;
        key.extend_from_slice(url);
        key.push(0x1f);
        key.extend_from_slice(username);
        Some(())
    }

    /// server.activeCustomHeaders(): the named pairs, borrowed from the
    /// boxed account for the client's lifetime.
    #[inline(always)]
    pub(super) fn headers(&self) -> Option<Vec<(&'static [u8], &'static [u8])>> {
        let account: &'static Account = unsafe { &*ptr::from_ref(self) };
        let mut headers = Vec::new();
        if headers.try_reserve_exact(2).is_err() {
            return None;
        }
        for (name, value) in &account.header {
            if !name.is_empty() {
                headers.push((name.bytes(), value.bytes()));
            }
        }
        Some(headers)
    }

    /// The rest of onEnter's client set-up: setServer with the normalized
    /// URL, setTokens with the stored tokens, setAcceptLanguage and
    /// resetAuthState.
    #[inline(always)]
    pub(super) fn configure(
        &mut self,
        http: Http,
        headers: &'static [(&'static [u8], &'static [u8])],
        language: Vec<u8>,
        tokens: [Vec<u8>; 3],
        implicit_version: Option<&'static [u8]>,
    ) -> Option<Client<'static, Http>> {
        let [access, refresh, endpoint] = tokens;
        let client = Client::new(
            http,
            Server {
                url: b"",
                username: b"",
                password: b"",
                headers: &[],
                language: b"",
                implicit_version: None,
            },
            Tokens {
                access,
                refresh,
                endpoint,
            },
        );
        let mut normalized = Vec::new();
        if !self.url.is_empty() {
            use crate::opds::client::Transport;
            match client.http.resolve(self.url.bytes(), b"") {
                Ok(url) => normalized = url,
                Err(_) => return None,
            }
        }
        self.language = language;
        self.normalized = normalized;
        let mut client = client;
        let account: &'static Account = unsafe { &*ptr::from_ref(self) };
        client.server = Server {
            url: &account.normalized,
            username: account.username.bytes(),
            password: account.password.bytes(),
            headers,
            language: &account.language,
            implicit_version,
        };
        client.reset_auth();
        Some(client)
    }
}

/// persistTokens: write the client's tokens under the server key.
pub(super) fn save_tokens(account: &Account, client: &Client<'static, Http>) -> bool {
    let tokens = &client.tokens;
    let ok = stores::put_tokens(
        &account.key,
        &tokens.access,
        &tokens.refresh,
        &tokens.endpoint,
    );
    if !ok {
        log(Log::TokensFailed, c(&account.url), ptr::null(), 0);
    }
    ok
}

/// fetchFeed's request: the client's fetch, then persistTokens when an
/// auth handshake changed the tokens.
#[inline(always)]
pub(super) fn fetch(
    client: &mut Client<'static, Http>,
    account: &Account,
    url: &[u8],
) -> Result<Feed, Failure> {
    let result = client.fetch(url);
    if client.dirty() {
        save_tokens(account, client);
    }
    result
}

/// CatalogActivity::downloadFile for the shared download loop.
pub(super) struct ShellDownloads<'a, S: Screen> {
    pub(super) shell: &'a Shell<S>,
    pub(super) dest: &'a [u8],
    pub(super) disposition: Option<&'a mut Text>,
}
impl<S: Screen> Downloads for ShellDownloads<'_, S> {
    fn download(
        &mut self,
        url: &[u8],
        user: &[u8],
        password: &[u8],
        headers: &[(&[u8], &[u8])],
    ) -> u32 {
        self.shell.download(Transfer {
            url,
            dest: self.dest,
            user,
            password,
            headers,
            post: None,
            disposition: self.disposition.as_deref_mut(),
        }) as u32
    }
    fn last_status(&self) -> i32 {
        self.shell.last_status()
    }
    fn last_redirected(&self) -> bool {
        self.shell.last_redirected()
    }
    fn cancelled(&self) -> bool {
        self.shell.cancel_requested()
    }
}

/// downloadBook's transfer loop: the download credentials, one retry after
/// authenticateDownload for a direct 401 from the catalog's origin, and
/// persistTokens when that sign-in changed them. The status line is kept
/// across the sign-in. An allocation failure in the sign-in ends the
/// download with Error::Allocation (the memory error), not with the 401
/// result; the native code aborts there.
#[inline(always)]
pub(super) fn download_book<S: Screen>(
    client: &mut Client<'static, Http>,
    account: &Account,
    url: &[u8],
    downloads: &mut ShellDownloads<'_, S>,
) -> Result<u32, Error> {
    let mut out_of_memory = false;
    let result =
        http_opds::download_book(client, url, &account.normalized, downloads, |client, d| {
            let mut title = Text::default();
            if !d.shell.status(&mut title) {
                out_of_memory = true;
                return false;
            }
            let signed_in = client.authenticate_download(url);
            let restored = !d.shell.status_failed() && d.shell.set_status(title.bytes());
            if client.dirty() {
                save_tokens(account, client);
            }
            out_of_memory = !restored || matches!(signed_in, Err(Failure::Allocation));
            // Not signed in: the loop returns without a second transfer.
            !out_of_memory && matches!(signed_in, Ok(true))
        });
    if out_of_memory {
        return Err(Error::Allocation);
    }
    result
}
