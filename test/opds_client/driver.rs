// app::catalog::opds for the host differential: the shipping requests.rs
// and the case driver that calls it.
use crate::app::resources::Text;
use core::ffi::c_char;
#[path = "../../rust/crates/xp-ffi/src/app/catalog/opds/requests.rs"]
pub mod requests;

fn c(text: &Text) -> *const c_char {
    text.as_ptr().cast()
}
mod native {
    use core::ffi::c_char;
    pub(super) enum Log {
        TokensFailed = 11,
    }
    pub(super) fn log(_: Log, _: *const c_char, _: *const c_char, _: i32) {}
}

use crate::http_transfer::opds::{self as http_opds, Http};
use crate::opds::{client::*, Error};
use crate::{auth, copy, field, number};
use requests::{Account, ShellDownloads};
pub struct Harness;
impl crate::app::catalog::shell::Screen for Harness {}
pub type Shell = crate::app::catalog::shell::Shell<Harness>;

/// The server copy of Opds::build with new_screen's token key, in a
/// block that does not move while the client borrows it.
fn account<'a>(
    out: &'a mut Vec<Account>,
    url: &[u8],
    user: &[u8],
    password: &[u8],
    headers: [&[u8]; 4],
) -> Option<&'a mut Account> {
    let text = |s: &[u8]| Text::copy(s).ok();
    out.try_reserve_exact(1).ok()?;
    out.push(Account {
        name: Text::default(),
        url: text(url)?,
        username: text(user)?,
        password: text(password)?,
        header: [
            (text(headers[0])?, text(headers[1])?),
            (text(headers[2])?, text(headers[3])?),
        ],
        normalized: Vec::new(),
        language: Vec::new(),
        key: Vec::new(),
    });
    let account = out.last_mut()?;
    account.set_key()?;
    Some(account)
}

/// One case on the shipping steps. `headers` are the two custom
/// header rows of the server; empty names are inactive.
pub fn run(input: [&[u8]; 9], headers: [&[u8]; 4], http: Http, wolf: bool) -> Result<(), Error> {
    let [kind, url, username, password, language, access, refresh, endpoint, root] = input;
    let mut block = Vec::new();
    let account =
        account(&mut block, root, username, password, headers).ok_or(Error::Allocation)?;
    // Opds::connect after Http::new and the UI language.
    let active = account.headers().ok_or(Error::Allocation)?;
    let active: &'static [(&[u8], &[u8])] = unsafe { &*core::ptr::from_ref(&active[..]) };
    let tokens = [copy(access)?, copy(refresh)?, copy(endpoint)?];
    let mut lang = Vec::new();
    lang.try_reserve_exact(language.len())?;
    lang.extend_from_slice(language);
    let implicit: Option<&'static [u8]> = wolf.then_some(b"fixture");
    let mut client = account
        .configure(http, active, lang, tokens, implicit)
        .ok_or(Error::Allocation)?;
    let account: &Account = account;
    if kind == b"reload" {
        // Opds::start releases the rows before the next fetch.
        let first = requests::fetch(&mut client, account, url).map_err(|_| Error::Allocation)?;
        assert!(!first.entries.is_empty());
        drop(first);
    }
    let book = kind == b"book";
    match kind {
        b"book" => {
            // Opds::download_book's transfer loop, through the
            // shell's downloadFile (shell/transfer.rs).
            let shell = Shell::new();
            shell.set_status(b"Book title");
            let mut downloads = ShellDownloads {
                shell: &shell,
                dest: b"/book.epub",
                disposition: None,
            };
            let result = requests::download_book(&mut client, account, url, &mut downloads)?;
            let mut status = Text::default();
            shell.status(&mut status);
            assert_eq!(status.bytes(), b"Book title");
            number(result);
            // lastDownloadStatus, then HttpDownloader::lastStatus.
            number(shell.last_status() as u32);
            number(shell.status_value() as u32);
            number(shell.last_redirected() as u32);
        }
        b"cover" => {
            number(http_opds::download_cover(&mut client, url, b"/cover.jpg")?);
        }
        b"license" => {
            let mut text = Vec::new();
            let response = http_opds::fetch_license(&mut client, url, 256 * 1024, &mut text)?;
            number(response.ok as u32);
            number(response.status as u32);
            field(&text);
        }
        b"download" => {
            auth(client.download_auth(url));
            let ok = client
                .authenticate_download(url)
                .map_err(|_| Error::Allocation)?;
            number(ok as u32);
        }
        b"description" => match client.description(url) {
            Ok(template) => {
                number(1);
                field(&template);
            }
            Err(Error::Invalid) => {
                number(0);
                field(b"");
            }
            Err(e) => return Err(e),
        },
        b"publication" => match client.publication(url) {
            Ok(p) => {
                number(1);
                field(&p.entry.title);
                field(&p.entry.author);
                field(&p.entry.href);
                field(&p.entry.cover_href);
            }
            Err(Error::Invalid) => {
                number(0);
                for _ in 0..4 {
                    field(b"");
                }
            }
            Err(e) => return Err(e),
        },
        b"indirect" => match client.indirect(url) {
            Ok((link, epub)) => {
                number(1);
                field(&link);
                number(epub as u32);
            }
            Err(Error::Invalid) => {
                number(0);
                field(b"");
                number(0);
            }
            Err(e) => return Err(e),
        },
        _ => match requests::fetch(&mut client, account, url) {
            Ok(feed) => {
                number(0);
                field(&feed.title);
                field(&feed.search_template);
                field(&feed.search_description);
                for page in [&feed.first, &feed.previous, &feed.next, &feed.last] {
                    field(page);
                }
                number(feed.entries.len() as u32);
                for row in &feed.entries {
                    field(feed.arena.get(row.title));
                    field(feed.arena.get(row.href));
                }
            }
            Err(Failure::Allocation) => return Err(Error::Allocation),
            Err(Failure::AuthFailed) => number(1),
            Err(Failure::CredentialsMissing) => number(2),
            Err(Failure::ParseFailed) => number(3),
            Err(Failure::FetchFailed) => number(4),
        },
    }
    if !book {
        number(client.http.last_status as u32);
        number(client.http.last_redirected as u32);
    }
    number(client.basic() as u32);
    number(client.missing() as u32);
    number(client.dirty() as u32);
    if client.dirty() {
        field(&client.tokens.access);
        field(&client.tokens.refresh);
        field(&client.tokens.endpoint);
    }
    for target in [
        root,
        url,
        b"HTTPS://x@A.TEST:443/d",
        b"http://a.test/d",
        b"https://a.test:444/d",
        b"https://b.test/d",
    ] {
        auth(client.download_auth(target));
    }
    drop(client);
    Ok(())
}
