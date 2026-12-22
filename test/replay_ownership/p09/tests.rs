unsafe extern "C" fn first(_: Raw, _: Use, _: Raw, _: Raw, _: bool) -> bool {
    true
}
unsafe extern "C" fn other(_: Raw, _: Use, _: Raw, _: Raw, _: bool) -> bool {
    false
}
unsafe extern "C" fn visit(_: Raw, _: Raw) {}

#[test]
fn tail_after_growth_and_unused_hits() {
    let mut arena = core::mem::MaybeUninit::<[Command; 128]>::uninit();
    let mut hits = [0usize; 16];
    let fallback = hits.as_mut_ptr().cast();
    let mut scene: SceneView = unsafe { core::mem::zeroed() };
    scene.commands = arena.as_mut_ptr().cast();
    for capacity in [6, 32, 48, 128] {
        for settings in [true, false] {
            for used in 0..=capacity + 1 {
                for interactions in [0, 1] {
                    let mut loan = Bands::new(fallback, first, 6, fallback, settings);
                    scene.command_count = used;
                    scene.interaction_count = interactions;
                    unsafe { Bands::record(loan.raw(), &scene, capacity) };
                    let expected = if used == 0 || used > capacity {
                        ptr::null_mut()
                    } else if used + 2 <= capacity {
                        scene
                            .commands
                            .wrapping_add(usize::from(capacity - 2))
                            .cast_mut()
                            .cast()
                    } else if !settings && interactions == 0 {
                        fallback
                    } else {
                        ptr::null_mut()
                    };
                    assert_eq!(loan.slot, expected);
                    assert_eq!(loan.capacity, capacity);
                }
            }
        }
    }
}

#[test]
fn live_pair_and_delivery_are_exclusive() {
    let mut receipt = [0usize; 16];
    let live = receipt.as_mut_ptr().cast::<c_void>();
    let mut loan = Bands::new(live, first, 6, ptr::null_mut(), false);
    let null = ptr::null_mut();
    unsafe {
        let pair = live.cast::<Source>();
        let count = live.byte_add(28).cast::<u16>();
        count.write(6);
        for (owner, replay) in [
            (null, Some(first as Replay)),
            (live, None),
            (live, Some(other as Replay)),
        ] {
            pair.write(Source { owner, replay });
            assert!(!Bands::matches(live, live, first));
        }
        pair.write(Source {
            owner: live,
            replay: Some(first),
        });
        assert!(!Bands::matches(null, live, first));
        assert!(Bands::matches(live, live, first));
        assert_eq!(loan.borrow(live, None, null, null, false), None);
        assert_eq!(loan.borrow(live, Some(visit), null, live, false), None);
        for n in [0, 7] {
            count.write(n);
            assert_eq!(loan.borrow(live, None, null, live, true), None);
        }
        count.write(6);
        assert_eq!(loan.borrow(live, Some(visit), live, null, false), Some(6));
        assert_eq!(loan.context, live);
        assert!(!loan.repeat && loan.visit.is_some());
        assert_eq!(loan.borrow(live, None, null, live, true), Some(6));
        assert!(loan.repeat && loan.visit.is_none());
        assert_eq!(loan.rows, live);
        Bands::save_error(loan.raw(), true);
        assert!(loan.save_error);
    }
}
