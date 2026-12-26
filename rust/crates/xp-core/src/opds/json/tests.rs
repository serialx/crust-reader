#![forbid(unsafe_code)]
extern crate std;
use super::*;
use core::fmt::Write;
use std::{process::Command, string::String};

#[derive(Default)]
struct Record(String);
impl Record {
    fn number(&mut self, n: impl core::fmt::Display) {
        write!(self.0, "{n}|").unwrap();
    }
    fn flag(&mut self, b: bool) {
        self.number(u8::from(b));
    }
    fn text(&mut self, bytes: &[u8]) {
        for b in bytes {
            write!(self.0, "{b:02x}").unwrap();
        }
        self.0.push('|');
    }
    fn feed(&mut self, feed: &Feed, failed: bool) {
        self.flag(failed);
        self.flag(feed.truncated());
        self.number(feed.truncated_entry_total());
        self.number(feed.current_page);
        self.number(feed.page_count);
        for text in [
            &feed.title,
            &feed.search_template,
            &feed.next,
            &feed.previous,
            &feed.first,
            &feed.last,
            &feed.shelf,
            &feed.wishlist,
            &feed.history,
        ] {
            self.text(text);
        }
        assert!(feed.search_description.is_empty());
        for rows in [&feed.entries, &feed.facets] {
            self.number(rows.len());
            for e in rows {
                self.flag(e.kind == Kind::Book);
                self.flag(e.purchase);
                self.flag(e.indirect);
                self.flag(e.lcp_license);
                for span in [
                    e.title,
                    e.author,
                    e.href,
                    e.id,
                    e.heading,
                    e.detail,
                    e.self_href,
                    e.description,
                    e.cover_href,
                ] {
                    self.text(feed.arena.get(span));
                }
            }
        }
    }
    fn publication(&mut self, doc: Publication, valid: bool, resolver: Resolver) {
        let e = doc.entry;
        let a = doc.availability;
        for text in [
            &e.title,
            &e.author,
            &e.description,
            &doc.language,
            &doc.publisher,
            &doc.published,
            &e.cover_href,
            &e.href,
            &e.detail,
            &a.state,
        ] {
            self.text(text);
        }
        for n in [
            a.copies_total,
            a.copies_available,
            a.holds_total,
            a.holds_position,
        ] {
            self.number(n);
        }
        let result = resolver.finish();
        for flag in [
            a.present(),
            e.indirect,
            e.purchase,
            valid,
            result.is_ok(),
            result == Ok(true),
        ] {
            self.flag(flag);
        }
        self.text(resolver.href());
    }
}

fn blocks(n: usize) -> Blocks {
    Blocks {
        internal: 4096 + n * 228,
        psram: 0,
    }
}

#[test]
fn sdk_parity() {
    let output = Command::new("python3")
        .args(["../../../test/opds2_compat/oracle.py", "--cases"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let cases = core::str::from_utf8(&output.stdout).unwrap();
    assert!(cases.lines().count() >= 30);
    for line in cases.lines() {
        let mut fields = line.split(' ');
        let name = fields.next().unwrap();
        let rows = fields.next().unwrap().parse().unwrap();
        let facets: fn() -> Blocks = match fields.next().unwrap() {
            "0" => || blocks(0),
            "3" => || blocks(3),
            "24" => || blocks(24),
            _ => panic!("unknown facet capacity"),
        };
        let lang = match fields.next().unwrap() {
            "-" => &[][..],
            lang => lang.as_bytes(),
        };
        let hex = fields.next().unwrap();
        let input: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let expected = fields.next().unwrap();
        for chunk in [1, 7, 31, 1024, 2048, 1 << 30] {
            let mut p = FeedParser::new(blocks(rows), facets, lang);
            let mut doc = PublicationParser::new(lang);
            let mut resolver = Resolver::default();
            for bytes in input.chunks(chunk) {
                if let Ok(feed) = &mut p {
                    assert_ne!(feed.write(bytes), Err(Error::Allocation));
                }
                for result in [doc.write(bytes), resolver.write(bytes)] {
                    assert_ne!(result, Err(Error::Allocation));
                }
            }
            let mut record = Record::default();
            match p {
                Ok(mut feed) => {
                    let failed = feed.finish().is_err();
                    record.feed(&feed.into_feed(), failed);
                }
                Err(Error::Allocation) if rows < 8 => record.feed(&Feed::default(), true),
                Err(_) => panic!("{name}: unexpected reservation error"),
            }
            let valid = doc.finish().is_ok();
            record.publication(doc.into_publication(), valid, resolver);
            if record.0 != expected {
                let field = record
                    .0
                    .split('|')
                    .zip(expected.split('|'))
                    .position(|(a, b)| a != b);
                panic!(
                    "{name} chunk {chunk} field {field:?}: got {:?}, expected {:?}",
                    record.0.split('|').nth(field.unwrap_or(0)),
                    expected.split('|').nth(field.unwrap_or(0))
                );
            }
        }
    }
}
