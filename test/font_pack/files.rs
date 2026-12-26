// SAFETY(unsafe_code): The host observer owns the product plan and keeps the borrowed font and job bitmaps live until the plan drops.
pub fn counts(
    font: &xp_core::font::raw::FontData,
    jobs: &[(u32, Draw, &[u8])],
    pending: bool,
) -> [usize; 6] {
    // SAFETY: the plan is uniquely owned until drop, borrowed font bits stay
    // live for this call and all indices are created by this same arena.
    unsafe {
        let raw = xp_ui_plan_create(528, 792, BUDGET);
        assert!(!raw.is_null());
        let mut plan = Box::from_raw(raw);
        let target = GlyphTarget {
            width: 528,
            height: 792,
            clip: Clip {
                left: 0,
                top: 0,
                right: 528,
                bottom: 792,
            },
            ..core::mem::zeroed()
        };
        for &(cp, ref draw, bits) in jobs {
            plan.place(draw, bits, true, &target, pending.then_some((1, 0, cp)))
                .unwrap();
        }
        if pending {
            let owner = Owner(font);
            let mut degraded = false;
            plan.bind_files(&owner, &mut degraded).unwrap();
            assert!(!degraded);
        }
        let mut desc = if pending {
            plan.copied_glyphs
        } else {
            plan.borrowed_glyphs
        };
        let mut count = 0;
        while desc != END {
            desc = plan.arena.get::<Descriptor>(desc).previous;
            count += 1;
        }
        let (mut headers, mut positions) = (0, 0);
        let mut at = plan.first;
        while at != END {
            let h = plan.arena.get::<Header>(at);
            assert_eq!(h.kind, TEXT);
            positions += plan.arena.get::<Run>(h.payload).count as usize;
            headers += 1;
            at = h.next;
        }
        [
            positions,
            count,
            headers,
            plan.arena.count as usize,
            xp_ui_plan_bytes(&plan),
            plan.records.next,
        ]
    }
}
