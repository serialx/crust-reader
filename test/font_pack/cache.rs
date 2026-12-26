// SAFETY(unsafe_code): The host observer borrows static single-stream records and consumes each pixel loan before mutating or clearing its cache.
pub struct Reader(Box<FontCacheOwner>);
impl Reader {
    pub fn new() -> Self {
        reset(0);
        Self(owner())
    }
    pub unsafe fn picture(&mut self, f: &FontData, g: &Glyph, i: usize) -> &[u8] {
        let ptr = self.0.bitmap(f, g, i as u32, &physical());
        assert!(!ptr.is_null());
        core::slice::from_raw_parts(ptr, g.data_length as usize)
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: the exclusive loan ends before the cache is freed.
        unsafe {
            self.0.clear_builtin(&physical());
        }
        reset(0);
    }
}

use xp_core::glyph::{BitmapSource, PageSlot};

fn view(font: &FontData, epoch: &AtomicU32, cache: &FontCacheOwner) -> BitmapSource {
    BitmapSource {
        generation: epoch,
        captured_generation: epoch.load(std::sync::atomic::Ordering::Relaxed),
        font,
        glyph_count: 2,
        bitmap_len: 4,
        slots: cache.cache().slots.as_ptr().cast::<PageSlot>(),
        slot_count: cache.cache().count.into(),
        overflow_first: ptr::null(),
        overflow_stride: 0,
        overflow_count: 0,
    }
}

fn transcript() -> Vec<Event> {
    HEAP.with(|h| core::mem::take(&mut h.borrow_mut().events))
}
fn no_loans() {
    HEAP.with(|h| assert!(h.borrow().live.is_empty()));
}

#[test]
fn generation_and_record_rejection() {
    let mut o = Reader::new();
    let epoch = AtomicU32::new(7);
    unsafe extern "C" fn invalidate(ctx: *mut c_void, _: *const Registry) {
        // SAFETY: this test keeps epoch alive throughout the registered calls.
        unsafe {
            (*ctx.cast::<AtomicU32>()).fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let io = Physical {
        context: ptr::from_ref(&epoch).cast_mut().cast(),
        generation: invalidate,
        ..physical()
    };
    let f = compressed();
    // SAFETY: use the real generation callback to invalidate a captured view.
    // Misaligned and one-past addresses must be rejected before a read.
    unsafe {
        assert_eq!(o.0.prewarm_data(&f, b"AB", &io), 0);
        let mut source = view(&f, &epoch, &o.0);
        let first = f.record(0);
        assert!(source.resolve_record(first).is_some());
        for bad in [ptr::null(), first.byte_add(1), f.glyph.add(2).cast()] {
            assert!(source.resolve_record(bad).is_none(), "invalid record");
        }
        source.slot_count = 0;
        assert!(source.resolve_record(first).is_none());
        source.slot_count = 1;
        let other = compressed();
        source.font = &other;
        assert!(
            source.resolve_record(first).is_none(),
            "slot belongs to another face"
        );
        source.font = &f;
        o.0.prewarm_data(&f, b"AB", &io);
        assert_eq!(epoch.load(std::sync::atomic::Ordering::Relaxed), 9);
        assert!(source.resolve_record(first).is_none(), "stale generation");
        o.0.clear_builtin(&io);
        assert!(source.resolve_record(first).is_none());
        assert_eq!(o.0.prewarm_data(&f, b"AB", &io), 0);
        assert!(source.resolve_record(first).is_none(), "slot recycled");
        assert!(view(&f, &epoch, &o.0).resolve_record(first).is_some());
        assert_eq!(o.picture(&f, &GLYPHS[0], 0), [0x1b, 0x90]);
    }
}

#[test]
fn raw_extent_and_corrupt_stream() {
    let o = Reader::new();
    let io = physical();
    let epoch = AtomicU32::new(0);
    let raw = FontData {
        groups: ptr::null(),
        group_count: 0,
        ..compressed()
    };
    // SAFETY: the raw slice is physically present even when the reported
    // extent is shorter. The corrupt stream stays inside BYTES.
    unsafe {
        let mut source = view(&raw, &epoch, &o.0);
        let second = raw.record(1);
        assert_eq!(source.resolve_record(second).unwrap().len, 2);
        source.bitmap_len = 3;
        assert!(
            source.resolve_record(second).is_none(),
            "past bitmap extent"
        );
        let damaged = Group {
            compressed_size: 8,
            ..GROUP
        };
        let font = FontData {
            groups: &damaged,
            ..compressed()
        };
        assert_eq!(o.0.prewarm_data(&font, b"AB", &io), 1);
        assert!(view(&font, &epoch, &o.0)
            .resolve_record(font.record(1))
            .is_none());
        assert!(o.0.bitmap(&font, &GLYPHS[0], 0, &io).is_null());
        assert_eq!(
            transcript().iter().filter(|e| **e == Event::Log(1)).count(),
            2
        );
        o.0.clear_builtin(&io);
        no_loans();
        let clean = compressed();
        assert_eq!(o.0.prewarm_data(&clean, b"AB", &io), 0);
        o.0.clear_builtin(&io);
    }
}

#[test]
fn refused_page_and_partial_group() {
    use Event::*;
    let bytes = [1, 2, 0, 253, 255, 0x18, 0xe4, 1, 2, 0, 253, 255, 0x55, 0xaa];
    let groups = [
        Group {
            compressed_size: 7,
            uncompressed_size: 2,
            glyph_count: 1,
            ..GROUP
        },
        Group {
            compressed_offset: 7,
            compressed_size: 7,
            uncompressed_size: 2,
            glyph_count: 1,
            first_glyph_index: 1,
        },
    ];
    let glyphs = [
        GLYPHS[0],
        Glyph {
            data_offset: 0,
            ..GLYPHS[1]
        },
    ];
    let font = FontData {
        bitmap: bytes.as_ptr(),
        groups: groups.as_ptr(),
        group_count: 2,
        glyph: glyphs.as_ptr(),
        ..compressed()
    };
    let epoch = AtomicU32::new(0);
    let io = physical();
    for fail in 1..=4 {
        reset(fail);
        let o = owner();
        // SAFETY: stored blocks are separate complete 2-byte groups. Any
        // failed group's entry is probed only through the checked slot view.
        unsafe {
            assert_eq!(
                o.prewarm_data(&font, b"AB", &io),
                if fail <= 2 { 2 } else { 1 }
            );
            let mut events = vec![Generation, Alloc(4), Alloc(24)];
            if fail <= 2 {
                events.extend([Log(8), Free(if fail == 1 { 24 } else { 4 })]);
            } else {
                for j in 3..=4 {
                    events.extend([Alloc(2), if j == fail { Log(9) } else { Free(2) }]);
                }
                events.push(Log(10));
            }
            assert_eq!(transcript(), events, "request {fail}");
            let s = view(&font, &epoch, &o);
            for (i, g) in glyphs.iter().enumerate() {
                let ptr = font.record(i);
                let kept = s.resolve_record(ptr).is_some();
                assert_eq!(kept, fail > 2 && fail != i + 3, "partial slot");
                let b = o.bitmap(&font, g, i as u32, &io);
                assert!(!b.is_null());
                assert_eq!(
                    core::slice::from_raw_parts(b, 2),
                    if i == 0 { [0x1b, 0x90] } else { [0x55, 0xaa] }
                );
            }
            o.clear_builtin(&io);
            no_loans();
            assert_eq!(o.prewarm_data(&font, b"AB", &io), 0);
            assert_eq!(o.cache().count, 1);
            o.clear_builtin(&io);
            no_loans();
        }
    }
}

#[test]
fn hot_and_scratch_refusal() {
    use Event::*;
    let font = compressed();
    let io = physical();
    for fail in [1, 2] {
        reset(fail);
        let o = owner();
        // SAFETY: the fixture does not retain a picture across clear.
        unsafe {
            assert!(o.bitmap(&font, &GLYPHS[1], 1, &io).is_null());
            assert_eq!(
                transcript(),
                if fail == 1 {
                    vec![Alloc(4), Log(3)]
                } else {
                    vec![Alloc(4), Alloc(2), Log(4)]
                }
            );
            o.clear_builtin(&io);
            assert_eq!(
                transcript(),
                if fail == 1 {
                    vec![Generation]
                } else {
                    vec![Generation, Free(4)]
                }
            );
            no_loans();
            let b = o.bitmap(&font, &GLYPHS[1], 1, &io);
            assert!(!b.is_null());
            assert_eq!(core::slice::from_raw_parts(b, 2), [0x55, 0xaa]);
            o.clear_builtin(&io);
            assert_eq!(
                transcript(),
                [Alloc(4), Alloc(2), Generation, Free(4), Free(2)]
            );
            no_loans();
        }
    }
}

#[test]
fn repeated_style_pressure() {
    let font = compressed();
    let slot = &font as *const _;
    let epoch = AtomicU32::new(0);
    let mut r = registry(&epoch);
    register(&mut r, 7, &slot);
    let mut sd = Sd::default();
    let io = physical();
    let o = Reader::new();
    // SAFETY: all four requested styles resolve to the same stable regular
    // slot. Keep the registry and face live until every loan ends.
    unsafe {
        for n in [4, 8] {
            assert_eq!(
                o.0.prewarm(&r, 7, request(c"AB", 15, true), &io, &mut sd),
                0,
                "style admission"
            );
            assert_eq!(o.0.cache().count, n, "style admission");
        }
        transcript();
        assert_eq!(o.0.prewarm_data(&font, b"AB", &io), -1);
        assert_eq!(transcript(), [Event::Log(5)]);
        o.0.clear_builtin(&io);
        no_loans();
        assert_eq!(o.0.prewarm_data(&font, b"AB", &io), 0);
        assert_eq!(o.0.cache().count, 1);
    }
}

// A larger miss first releases the small allocation. A refusal must not leave
// a dangling hot group, a positive capacity, or an unowned scratch pointer.
#[test]
fn growth_refusal() {
    use Event::*;
    let bytes = [1, 1, 0, 254, 255, 0x1b, 1, 2, 0, 253, 255, 0x55, 0xaa];
    let groups = [
        Group {
            compressed_size: 6,
            uncompressed_size: 1,
            glyph_count: 1,
            ..GROUP
        },
        Group {
            compressed_offset: 6,
            compressed_size: 7,
            uncompressed_size: 2,
            glyph_count: 1,
            first_glyph_index: 1,
        },
    ];
    let glyphs = [
        Glyph {
            width: 4,
            height: 1,
            data_length: 1,
            ..GLYPHS[0]
        },
        Glyph {
            data_offset: 0,
            ..GLYPHS[1]
        },
    ];
    let font = FontData {
        bitmap: bytes.as_ptr(),
        groups: groups.as_ptr(),
        group_count: 2,
        glyph: glyphs.as_ptr(),
        ..compressed()
    };
    let io = physical();
    for fail in [3, 4] {
        reset(fail);
        let o = owner();
        // SAFETY: pictures are checked before the next mutation.
        unsafe {
            let p = o.bitmap(&font, &glyphs[0], 0, &io);
            assert!(!p.is_null());
            assert_eq!(*p, 0x1b);
            assert!(o.bitmap(&font, &glyphs[1], 1, &io).is_null());
            let mut events = vec![Alloc(1), Alloc(1), Free(1), Alloc(2)];
            if fail == 3 {
                assert!(o.cache().hot.is_null());
                assert_eq!(o.cache().hot_capacity, 0);
                events.push(Log(3));
            } else {
                assert!(o.cache().scratch.is_null());
                assert_eq!(o.cache().scratch_capacity, 0);
                events.extend([Free(1), Alloc(2), Log(4)]);
            }
            assert_eq!(transcript(), events);
            let p = o.bitmap(&font, &glyphs[1], 1, &io);
            assert!(!p.is_null());
            assert_eq!(core::slice::from_raw_parts(p, 2), [0x55, 0xaa]);
            o.clear_builtin(&io);
            no_loans();
        }
    }
}

#[test]
fn glyph_and_group_pressure() {
    use Event::*;
    // Each codepoint gets one independently addressable group. All the groups
    // may refer to the same complete deflate block.
    let bytes = [1u8, 2, 0, 253, 255, 0x18, 0xe4];
    let interval = Interval {
        first: 0x400,
        last: 0x600,
        offset: 0,
    };
    let glyphs = [GLYPHS[0]; 513];
    let groups: Vec<_> = (0..513)
        .map(|index| Group {
            compressed_offset: 0,
            compressed_size: 7,
            uncompressed_size: 2,
            glyph_count: 1,
            first_glyph_index: index,
        })
        .collect();
    let font = FontData {
        bitmap: bytes.as_ptr(),
        groups: groups.as_ptr(),
        group_count: 513,
        intervals: &interval,
        glyph: glyphs.as_ptr(),
        ..compressed()
    };
    let epoch = AtomicU32::new(0);
    let io = physical();
    for n in [128usize, 129, 512, 513] {
        let text: String = (0..n)
            .map(|i| char::from_u32(0x400 + i as u32).unwrap())
            .collect();
        let o = Reader::new();
        // SAFETY: all 513 records and the shared block outlive this owner.
        // Only resolve the records whose indices fit the interval.
        unsafe {
            assert_eq!(o.0.prewarm_data(&font, text.as_bytes(), &io), 0);
            let mut events = vec![Generation];
            if n > 512 {
                events.push(Log(6));
            }
            if n > 128 {
                events.push(Log(7));
            }
            let accepted = n.min(512);
            events.extend([Alloc(2 * accepted), Alloc(12 * accepted)]);
            for _ in 0..128 {
                events.extend([Alloc(2), Free(2)]);
            }
            events.push(Log(10));
            assert_eq!(transcript(), events, "pressure trace");
            let mut source = view(&font, &epoch, &o.0);
            source.glyph_count = 513;
            for i in 0..513 {
                assert_eq!(
                    source.resolve_record(font.record(i)).is_some(),
                    i < 128,
                    "slot {i}"
                );
            }
            o.0.clear_builtin(&io);
            no_loans();
            assert_eq!(o.0.prewarm_data(&font, "\u{600}".as_bytes(), &io), 0);
            assert_eq!(o.0.cache().count, 1);
        }
    }
}

#[test]
fn single_stream_loans() {
    use Event::*;
    let font = crate::faces().into_iter().find(|f| f.is2_bit).unwrap();
    let io = physical();
    let epoch = AtomicU32::new(0);
    // SAFETY: the generated font and all its tables are static. Consume
    // each cached view before clearing or reusing the owner.
    unsafe {
        let face = xp_core::font::Font::new(font);
        let i = face.glyph_index(65).unwrap();
        let g = font.glyph_at(i);
        let bytes = g.data_length as usize;
        for fail in 0..=2 {
            reset(fail);
            let o = owner();
            assert_eq!(o.prewarm_data(font, b"A", &io), i32::from(fail != 0));
            let mut expected = vec![Generation, Alloc(bytes), Alloc(12)];
            if fail == 0 {
                expected.push(Log(10));
            } else {
                expected.extend([Log(8), Free(if fail == 1 { 12 } else { bytes })]);
            }
            assert_eq!(transcript(), expected, "single stream allocation order");
            o.clear_builtin(&io);
            no_loans();
            assert_eq!(o.prewarm_data(font, b"A", &io), 0);
            let mut s = view(font, &epoch, &o);
            s.glyph_count = i as u32 + 1;
            let hit = s.resolve_record(font.record(i)).unwrap();
            assert_eq!(hit.len, bytes as u32);
            assert_eq!(hit.data, o.bitmap(font, &g, i as u32, &io));
            assert!(s.resolve_record(font.record(i).byte_add(1)).is_none());
            o.clear_builtin(&io);
            no_loans();
        }
        reset(1);
        let o = owner();
        assert!(o.bitmap(font, &g, i as u32, &io).is_null());
        assert_eq!(transcript(), [Alloc(bytes), Log(4)]);
        o.clear_builtin(&io);
        assert!(!o.bitmap(font, &g, i as u32, &io).is_null());
        assert_eq!(transcript(), [Generation, Alloc(bytes)]);
        o.clear_builtin(&io);
        no_loans();
    }
}
