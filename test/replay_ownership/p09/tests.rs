use crate::app::{taken, APP};
struct Known;
impl Describe for Known {
    const KNOWN: bool = true;
}
struct Refused;
impl Describe for Refused {
    const KNOWN: bool = false;
}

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
    let mut commands = [Command::default(); 7];
    let mut scene: SceneView = unsafe { core::mem::zeroed() };
    scene.commands = commands.as_mut_ptr();
    let mut owned = [0usize; 7];
    let owner = owned.as_mut_ptr().cast::<c_void>();
    let mut slot = core::mem::MaybeUninit::<ShownList>::uninit();
    let live = slot.as_mut_ptr().cast::<c_void>();
    let mut loan = Bands::new(owner, first, 6, live, false);
    let null = ptr::null_mut();
    unsafe {
        // An update publishes the pair and the count of its commands.
        scene.command_count = 6;
        assert!(loan.install(&APP, &scene, &mut Refused, None).is_none());
        let update = loan.install(&APP, &scene, &mut Known, None).unwrap();
        loan.finish(update, "KOReaderAuth");
        assert_eq!(taken(), "install install finish");
        let shown = &mut *slot.as_mut_ptr();
        assert!(Bands::matches(live, owner, first));
        assert!(!Bands::matches(null, owner, first));
        assert!(!Bands::matches(live, owner, other));
        assert!(!Bands::matches(live, live, first));
        shown.source.owner = null;
        assert!(!Bands::matches(live, null, first));
        shown.source.owner = owner;

        // Exactly one target, and no more commands than the arena holds.
        assert_eq!(loan.borrow(live, None, null, null, false), None);
        assert_eq!(loan.borrow(live, Some(visit), null, live, false), None);
        for n in [0, 7] {
            shown.count = n;
            assert_eq!(loan.borrow(live, None, null, live, true), None);
        }
        shown.count = 6;

        // A visitor and a capture for one use get the rows in two steps, after the labels are gone.
        for (visitor, rows) in [(Some(visit as _), null), (None, live)] {
            assert_eq!(loan.borrow(live, visitor, live, rows, false), Some(6));
            assert_eq!((loan.context, loan.rows), (live, rows));
            assert!(!loan.repeat);
            let recorded = loan.replay(&APP, &scene, &mut Known);
            assert_eq!(taken(), "again");
            assert!(loan.lend(recorded) && taken() == "lend");
            let recorded = loan.replay(&APP, &scene, &mut Refused);
            assert!(!loan.lend(recorded) && taken() == "again");
        }
        // A visitor never gets a copy. Sleep gets one, and nothing is lent after it.
        assert_eq!(loan.borrow(live, Some(visit), live, null, true), Some(6));
        assert!(!loan.repeat);
        assert_eq!(loan.borrow(live, None, null, live, true), Some(6));
        let recorded = loan.replay(&APP, &scene, &mut Known);
        assert!(loan.lend(recorded) && taken() == "copy");
        let recorded = loan.replay(&APP, &scene, &mut Refused);
        assert!(!loan.lend(recorded) && taken() == "copy");

        // Only a settings list that will be kept takes over the popups.
        for (slot, expected) in [(live, "install(popups)"), (null, "install")] {
            let bands = Bands::new(owner, first, 6, slot, true);
            assert!(bands.install(&APP, &scene, &mut Known, None).is_some());
            assert_eq!(taken(), expected);
        }
        Bands::save_error(loan.raw(), true);
        assert!(loan.save_error);
    }
}
