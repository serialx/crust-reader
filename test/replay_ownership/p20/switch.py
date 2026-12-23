"""The edits that row 20 makes to xtc/resident.rs at its activation. The test runs them."""

SWITCH = (
    ("    band_geometry::BandGeometry, render::xp_native_reader_source as source,\n",
     "    band_geometry::BandGeometry,\n"),
    ("""type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
""", "use list::Use;\n"),
    ("""    labels: [*const u8; 2],
    progress: [u8; 2],
    bare: Replay,
""", "    labels: rows::Labels,\n"),
    ("""            labels: [ptr::null(); 2],
            progress: [255; 2],
            bare: replay,
""", "            labels: rows::Labels::NONE,\n"),
    # The error page: rows.rs records the scene that drawPageError recorded.
    ("#[repr(C)]\nstruct Delivery {", "struct Paint<'a> {", ""),
    ("""                && error(
                    app,
                    Delivery {
                        use_rows: None,
                        context: ptr::null_mut(),
                        detached: ptr::null_mut(),
                    },
                )
""", "                && rows::error(None, ptr::null_mut(), ptr::null_mut())\n"),
    ("""        return error(
            app::app().unwrap(),
            Delivery {
                use_rows,
                context,
                detached,
            },
        );
""", "        return rows::error(use_rows, context, detached);\n"),
    # The feed.
    ('unsafe extern "C" fn transfer(raw: Raw, frame: Raw, set: Pass) {',
     "unsafe fn transfer(raw: Raw, frame: &rows::Frame) {"),
    ("set(frame, 255);", "frame.repaint();"),
    ("set(frame, 1);", "frame.pass(1);"),
    ("set(frame, 2);", "frame.pass(2);"),
    ("set(frame, 0);", "frame.pass(0);"),
    ("""        let mut image = Image {
            context: ptr::from_mut(&mut raster).cast(),
            paint,
            transfer,
        };
        source(ptr::from_mut(&mut image).cast(), 10).then_some(true)
""", "        rows::upload(ptr::from_mut(&mut raster).cast(), transfer).then_some(true)\n"),
    # Publication and rows.
    ("        source(displayed.cast(), 11);\n", "        rows::publish(displayed);\n"),
    ("#[repr(C)]\nstruct Live<'a> {", 'unsafe extern "C" fn replay(', ""),
    ("""    let mut live = Live {
        raster: &raster,
        draw: Raster::paint,
        use_rows,
        context,
    };
    source(ptr::from_mut(&mut live).cast(), 12)
""", "    rows::lend(&raster, use_rows, context)\n"),
    ("// DetachedRows borrows this static operations table until release.\n", "impl Detached {", ""),
    ("        static OPS: Operations = Operations {", "        Some(())\n", """        let owner = Box::into_raw(owner);
        (*owner).changed = rows::adopt(out, owner);
"""),
)


def apply(text, edits=SWITCH):
    """Replace a text once, or everything from one marker up to the next."""
    for edit in edits:
        if text.count(edit[0]) != 1:
            raise ValueError(f"The switch anchor moved: {edit[0]!r}")
        start = text.index(edit[0])
        end = start + len(edit[0]) if len(edit) == 2 else text.index(edit[1], start)
        text = text[:start] + edit[-1] + text[end:]
    return text
