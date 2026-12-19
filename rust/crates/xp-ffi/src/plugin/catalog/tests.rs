use super::*;

pub(super) fn context() -> ContextVars<'static> {
    ContextVars {
        identity: Identity {
            family: b"crosspoint",
            version: b"test",
            capabilities: b"catalog.lists,catalog.notices",
            api: 1,
        },
        nav: Navigation {
            page: 1,
            ..Default::default()
        },
        credentials: Credentials::default(),
    }
}
pub(super) fn parse(raw: &[u8]) -> Document {
    Document::parse(raw, b"/plugins/example", &context().identity).unwrap()
}

#[test]
fn manifest_and_dynamic_index() {
    let mut ctx = context();
    let mut doc=parse(br#"{"config":{"file":"settings"},"token":{"file":"/shared"},
        "browse":{"url":"base","headers":{"a":"b"},"lists_headers":{"a":"index"},"lists_url":"index","lists_items":"data","lists_fields":{"id":"n.id","title":"t"},
        "page_size":32,"fields":{"version":"v","author":"description"},
        "lists":[{"title":"no","requires":null},{"title":"no","requires":["x"]},{"title":"one","requires":["catalog.lists"],"id":12,"notice":{"once":true,"id":"seen_1","message":"hello"}}]},
        "download":{"bundle":{"base":"root","files":"payload"},"dest_dir":"dir"}}"#);
    assert_eq!(doc.config_file, b"/plugins/example/settings");
    assert_eq!(doc.token_file, b"/shared");
    assert_eq!(doc.page_size, 16);
    assert_eq!(doc.fixed, 1);
    assert_eq!(doc.lists[0].id, b"12");
    assert_eq!(doc.lists[0].notice_id, b"seen_1");
    assert_eq!(doc.details[0], b"author");
    assert_eq!(doc.details[3], b"details.url");
    assert_eq!(doc.files, b"payload");
    assert_eq!(doc.dest, b"/plugins/example/dir");
    assert_eq!(doc.index.headers[0].1, b"index");
    let raw=br#"{"data":[{"t":"invalid"},{"t":42,"n":{"id":5},"url":"/catalog","notice":{"once":true,"id":"bad/"}}]}"#;
    assert_eq!(
        doc.update_lists(raw, b"https://example.invalid:8888/x", &ctx.identity),
        Some(2)
    );
    ctx.nav.list = Some(1);
    assert!(doc.lists[1].notice_id.is_empty());
    assert!(doc.active(&ctx.nav).0 == b"https://example.invalid:8888");
    assert_eq!(doc.browse.headers[0].1, b"b");
    let data = format!(
        r#"{{"data":[{}]}}"#,
        vec![r#"{"t":"a","url":"b"}"#; 65].join(",")
    );
    assert_eq!(
        doc.update_lists(data.as_bytes(), b"", &ctx.identity),
        Some(65)
    );
    assert!(Document::parse(&[b' '; 8193], b"", &ctx.identity).is_none());
    assert!(Document::parse(
        br#"{"browse":{"url":"a"},"download":{"dest_dir":"../d"}}"#,
        b"/plugins/p",
        &ctx.identity
    )
    .is_none());
}

#[test]
fn streaming_substitution_matches_native_template() {
    let mut ctx = context();
    ctx.credentials.token = b"{cfg.k}".to_vec();
    ctx.credentials.config = vec![
        (b"k".to_vec(), b"{cfg.n}".to_vec()),
        (b"n".to_vec(), b"{page}".to_vec()),
        (b"a".to_vec(), b"{".to_vec()),
    ];
    ctx.nav.page = 3;
    ctx.nav.query = b"a b".to_vec();
    ctx.nav.list = Some(0);
    let doc = parse(br#"{"browse":{"url":"base","lists":[{"title":"a","id":"q/"}]}}"#);
    let vars = doc.variables(&ctx, Some([b"foo", b"abc{}", b"{url}", b"a/b"]));
    let tokens = [
        "{token}",
        "{cfg.k}",
        "{cfg.n}",
        "{cfg.a}",
        "{page}",
        "{limit}",
        "{list_id_enc}",
        "{query}",
        "{query_raw}",
        "{id}",
        "{title_enc}",
        "{author}",
        "{url_enc}",
        "{device_code}",
        "{",
        "page}",
        "{offset}",
    ];
    // Aggregate from the native PluginCatalogTemplate.h, including failures
    // and remaining capacity. No request contents printed on mismatch.
    let mut hash = 0u64;
    let mut add = |n| hash = hash.wrapping_mul(31).wrapping_add(n);
    for a in tokens {
        for b in tokens {
            for c in tokens {
                let s = [a, b, c].concat();
                let (prefix, input) = s.as_bytes().split_at(2);
                for n in [0, 3, 14, 60] {
                    let out = vars.expand(prefix, input, true, n, Some(b"ok"));
                    add(u64::from(out.is_some()));
                    if let Some(out) = out {
                        for &v in &out {
                            if v == b' ' {
                                for b in b"%20" {
                                    add(*b as u64)
                                }
                            } else {
                                add(v as u64)
                            }
                        }
                        add((n - cost(&out)) as u64)
                    }
                }
            }
        }
    }
    assert_eq!(hash, 5799013931786063689);
}

#[test]
fn wire_charges_basic_and_escaped_url_before_io() {
    let ctx = context();
    let doc=parse(br#"{"browse":{"url":"https://example.invalid:8080/path"},"download":{"url":"{url}","username":"a","password":"b","headers":{"A":"B"}}}"#);
    let url = vec![b'c'; WIRE - 2 - b"AuthorizationBasic ".len() - 4];
    fn item(url: &[u8]) -> Item<'_> {
        [b"", b"", b"", url]
    }
    assert!(doc.file(&ctx, item(&url), None).is_some());
    let mut over = url;
    over[0] = b' ';
    assert!(doc.file(&ctx, item(&over), None).is_none());
    let (literal, headers) = doc
        .file(
            &ctx,
            item(b""),
            Some((b"https://example.invalid", b"//{url}")),
        )
        .unwrap();
    assert!(!headers && literal.spec.headers.is_empty() && literal.spec.url == b"//{url}");
    assert!(
        doc.details_url(&ctx, item(b"/a"), b"{url}").unwrap() == b"https://example.invalid:8080/a"
    );
}

#[test]
fn poll_published_before_io_and_adopts_only_after_save() {
    use core::cell::Cell;
    struct Io<'a>(&'a Cell<u32>, i32, &'static [u8]);
    impl Client for Io<'_> {
        fn request(&mut self, req: &Spec, limit: usize, file: Option<&[u8]>) -> (i32, Bytes) {
            assert!(file.is_none() && limit == API);
            if !req.headers.is_empty() {
                assert!(
                    self.0.get() > 0 && req.headers[0].1 == b"{device_code}" && req.body == b"a"
                );
            }
            (self.1, self.2.to_vec())
        }
    }
    let ctx = context();
    let doc=parse(br#"{"browse":{"url":"browse"},"auth":{"request":{"url":"start"},"poll":{"url":"poll","headers":{"h":"{device_code}"},"body":"{device_code}"}}}"#);
    let seen = Cell::new(0);
    let mut io = Io(&seen, 200, br#"{"user_code":"b","device_code":"a"}"#);
    let (mut challenge, first) = doc.begin(&ctx, &mut io, || 0).unwrap();
    assert_eq!(first, 5000);
    for (now, status, body, next, saved, outcome) in [
        (
            5000,
            400,
            &br#"{"error":"slow_down"}"#[..],
            10000,
            false,
            Ok(Outcome::Pending),
        ),
        (10000, -1, b"", 20000, false, Ok(Outcome::Pending)),
        (
            20000,
            200,
            br#"{"access_token":1}"#,
            30000,
            false,
            Err(Failure::Authentication),
        ),
        (
            30000,
            200,
            br#"{"access_token":1}"#,
            40000,
            true,
            Ok(Outcome::StartBrowse),
        ),
    ] {
        seen.set(0);
        io.1 = status;
        io.2 = body;
        assert_eq!(
            doc.poll(
                &ctx,
                &mut challenge,
                &mut io,
                || now,
                |v| seen.set(v),
                |_, _| saved
            ),
            outcome
        );
        assert_eq!(seen.get(), next)
    }
}

#[test]
fn credential_owner_reloads_config_and_adopts_only_saved_grant() {
    struct Io {
        log: Vec<u8>,
        write: bool,
        status: i32,
    }
    impl FilesIo for Io {
        fn read(&mut self, path: &[u8], limit: usize) -> Option<Bytes> {
            assert_eq!(limit, 2048);
            if path.ends_with(b"/config") {
                self.log.push(b'c');
                Some(br#"{"n":7}"#.to_vec())
            } else {
                self.log.push(b't');
                None
            }
        }
        fn write(&mut self, _: &[u8], body: &[u8]) -> bool {
            self.log.push(b'w');
            assert!(body == br#"{"saved":{"key":"8"}}"#);
            self.write
        }
    }
    impl Client for Io {
        fn request(&mut self, s: &Spec, limit: usize, _: Option<&[u8]>) -> (i32, Bytes) {
            self.log.push(b'g');
            assert!(s.body == b"7" && s.method == b"POST" && limit == 8192);
            (self.status, br#"{"access_token":8}"#.to_vec())
        }
    }
    let doc=parse(br#"{"config":{"file":"config"},"token":{"file":"saved","path":"saved.key"},"browse":{"url":"feed"},"auth":{"type":"password","request":{"url":"grant","body":"{cfg.n}"}}}"#);
    let mut ctx = context();
    let mut io = Io {
        log: vec![],
        write: true,
        status: 200,
    };
    assert!(doc.authorize(&mut ctx, &mut io, None).is_ok());
    assert!(ctx.credentials.token == b"8");
    assert_eq!(&io.log, b"ctcgw");
    for previous in [-1, 200, 302, 404] {
        assert_eq!(
            doc.authorize(&mut ctx, &mut io, Some(previous)),
            Err(previous)
        );
    }
    assert_eq!(&io.log, b"ctcgw");
    ctx.credentials.token = b"prior".to_vec();
    io.write = false;
    assert_eq!(doc.authorize(&mut ctx, &mut io, Some(401)), Err(401));
    io.status = -1;
    assert_eq!(doc.authorize(&mut ctx, &mut io, Some(403)), Err(403));
    assert_eq!(&io.log, b"ctcgwcgwcg");
    assert!(ctx.credentials.token == b"prior");
    assert!(!doc.save(&mut io, &[b'a'; 2048]));
}
