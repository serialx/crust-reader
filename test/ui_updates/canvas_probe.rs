// SAFETY(unsafe_code): A probe owns its canvas from prepare through finish.
// All pointers into its arena are read only during this interval.
#[no_mangle]
unsafe extern "C" fn prepare(
    canvas: Raw,
    state: &State,
    labels: &[*const c_char; 45],
    seed: i32,
    group: i32,
) {
    let mut c = Content::new(*labels);
    let cat = &mut c.catalogue;
    cat.strings
        .extend_from_slice(b"\0Fixture family\0A synthetic font family description\0Latin\0\0");
    cat.groups.push(52);
    let f = manifest::Family {
        name: 1,
        description: 16,
        start: 0,
        count: 2,
        total: 2048,
        mask: 1,
        installed: false,
        update: false,
    };
    cat.families.extend_from_slice(&[
        f,
        manifest::Family {
            installed: true,
            ..f
        },
    ]);
    for i in 0..seed {
        cat.families.push(manifest::Family {
            description: 0,
            count: 1,
            total: (i * 70001) as u32,
            mask: (i & 1) as u32,
            installed: i % 3 != 0,
            update: i % 4 == 1,
            ..f
        });
    }
    cat.filter(group);
    c.view.error.assign(c"Fixture transfer error", c"");
    c.view.painting = *state;
    canvas.cast::<Content>().write(c);
    let data = &mut *canvas.cast::<Content>();
    data.view
        .prepare(&data.catalogue, [c"2.1.0", c"9.9.9"], [5, 2]);
}
#[no_mangle]
unsafe extern "C" fn check_rows(canvas: Raw, indices: *const u32, n: usize, count: usize) -> bool {
    let d = &*canvas.cast::<Content>();
    d.view.rows.len() == count
        && (n == 0 && d.catalogue.indices.is_empty()
            || n > 0 && d.catalogue.indices.as_slice() == std::slice::from_raw_parts(indices, n))
}
#[no_mangle]
unsafe extern "C" fn labels_for(
    canvas: Raw,
    hint: u8,
    selected: i32,
    out: &mut [*const c_char; 6],
) {
    let d = &*canvas.cast::<Content>();
    *out = d.view.chrome(&d.catalogue, hint, selected);
    out[2..].rotate_right(1);
}
#[no_mangle]
unsafe extern "C" fn text(canvas: Raw, handle: u32) -> *const c_char {
    (*canvas.cast::<Content>()).view.text(handle)
}
#[no_mangle]
unsafe extern "C" fn finish(canvas: Raw) {
    ptr::drop_in_place(canvas.cast::<Content>());
}
