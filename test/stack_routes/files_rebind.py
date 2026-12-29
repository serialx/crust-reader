"""Rebind the frozen Files routes to the shared Session and row presenter."""

import kept_routes
import list_frame
import popup_layer as popups

SCREEN = "<xp_ffi::app::files::device::Screen as xp_ffi::app::Session>::"
PAINT = "xp_ffi::app::files::device::paint::"
SESSION = "rust/crates/xp-ffi/src/app/files/device.rs: impl application::Session for Screen"
DELIVER = "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::deliver_result"

# Files and Library record their rows in the same Rust list (epub/children/displayed.rs).
LISTS = "xp_ffi::app::epub::children::displayed::"
RESOURCE = LISTS + "resource"
PREPARE = [LISTS + "prepare_shelf", *list_frame.RECORDING, RESOURCE]
# The first picture draws a row from its saved cuts, below one more line buffer.
LINE = [f"<{LISTS}Recording>::line", f"<{LISTS}Recording>::line::{{closure#0}}", LISTS + "plain"]
LEAVES = "xp_ffi::app::scene::list::leaves::"
HEADER = [f"<{LISTS}Recording>::library_header", list_frame.HEADER[0]]


def rebind_leaf(chain, i, path, one, bind, hints):
    """Draw one leaf of the list below `path`, from chain[i] on."""
    bind(list_frame.SCENE, RESOURCE, "rust/crates/xp-ffi/src/ui_plan.rs (recorder.resource)")
    path = [*path, *PREPARE]
    draw, run, fit = "xp_ffi::app::text_paint::draw", "<xp_ffi::text_run::Run>::", "<xp_ffi::app::text_fit::Fit>::"
    pixels, width = "xp_native_draw_pixels", "xp_native_width"
    if hints in chain:
        canvas = "<xp_ffi::app::hints::Canvas>::"
        path += [list_frame.DRAW, LEAVES + "footer", "xp_ffi::app::hints::paint_ordered", "xp_ffi::app::hints::compose",
                 canvas + "groups", canvas + "label", draw, run + "paint_styled"]
        chain[i:chain.index(pixels)+1] = path
    elif any(n.startswith("GfxRenderer::drawUiText(") for n in chain):
        path += [*LINE, "xp_ffi::app::text_paint::paint", draw]
        if pixels in chain:
            chain[i:chain.index(pixels)+1] = [*path, run + "paint_styled"]
        else:
            chain[i:chain.index(width)+1] = [*path, fit + "wrap", fit + "truncate", fit + "measure", run + "width_styled"]
    else:
        j = next(j for j, n in enumerate(chain) if n.startswith("refreshSharedUiThemeTokens("))
        chain[i:j] = [*path, list_frame.DRAW, *list_frame.HEADER]


def rebind_files(chain, label, one, bind, proof, delivery, release_image=None):
    if label == "s1-render-icon-pixels":
        # This was always a Settings row, charged via the Files bitmap callback.
        paint = one("<xp_ffi::app::scene::painter::Binding>::new::paint::<crust_app::settings_widgets::root::")
        bind(chain[10], paint, "rust/crates/xp-ffi/src/app/scene/painter.rs: Binding::new")
        chain[11:] = [paint, "xp_ffi::app::icons::current", "xp_ffi::app::icons::mask",
                      "<xp_core::glyph::Surface>::pixel"]
        return True
    if label.startswith(("filebrowser-", "r2-native-parent-handler-0")):
        assert chain[8] == delivery[0]
        if label.startswith("filebrowser-delete"):
            chain[7] = chain[8].removesuffix("::{closure#0}")
        else:
            chain[7] = one("xp_ffi::app::keyboard::with_result::", "Application<xp_ffi::app::Owner>")
        returned = SCREEN + "returned"
        bind(delivery[-1], returned, SESSION, via=DELIVER)
        start = [*delivery[1:], returned]
        store = "<xp_ffi::app::clippings::Store<xp_ffi::app::clippings_native::Native, 16>>::"
        if label.startswith("filebrowser-"):
            delete = label.startswith("filebrowser-delete")
            i = next(i for i, n in enumerate(chain) if n.startswith("xp_clippings_"))
            if delete:
                start.append(one("xp_ffi::app::files::storage::remove_book::<"))
            if i + 1 == len(chain):
                start.append(store + ("delete_for_path" if delete else "move_book_with_state"))
            chain[9:i+1] = start
        elif "tlsf_malloc" in chain:
            chain[9:chain.index("heap_caps_malloc_base")] = start + [
                "<xp_ffi::app::resources::Text>::assign_parts", *allocation("u8")]
        elif "__ssprint_r" in label:
            # No rename printf remains. Charge a rename's clipping error and
            # the same logger and guarded emission tail.
            logger = "xp_ffi::app::epub::book_owner::log::with_tail"
            log = one("rustEpubResources(", "::{lambda(unsigned char, XpAppText, XpAppText)#1}::_FUN")
            i = next(i for i, n in enumerate(chain) if n.startswith("logPrintf("))
            path = [store + "move_book_with_state", store + "error"]
            if release_image:
                from release_proof import rename_log
                logger = "xp_ffi::app::epub::book_owner::log::formatted"
                proof["release rename log"] = rename_log(*path, logger, log, *release_image)
            else:
                path.append(one("<xp_ffi::app::clippings_native::Native as ", ">::log"))
            bind(logger, log, "rust/crates/xp-ffi/src/app/epub/book_owner/log.rs: with_tail")
            chain[9:i] = start + path + [logger, log]
        else:
            chain[9:] = start
        return True

    kind = label.removeprefix("native-filebrowser-")
    assert kind != label
    if kind in ("admission", "failed-back", "retry-request"):
        bind(chain[5], SCREEN + "input", SESSION)
        chain[6:] = [SCREEN + "input", {
            "admission": "<xp_ui::runtime::SceneGate>::input",
            "failed-back": "<xp_ui::home::file::State>::update_bound",
            "retry-request": "xp_ffi::app::request_update",
        }[kind]]
        return True
    render = SCREEN + "render"
    bind("xp_app_render", render, SESSION)
    path = [render, "<" + PAINT + "Display>::render_rows"]
    build = "xp_ffi::app::files::presentation::build"
    if kind.startswith(("measure-", "prewarm-")):
        warm = kind.startswith("prewarm-")
        content = chain[11]
        labels = "<xp_ffi::app::files::presentation::Labels as xp_ui::home::rows::Resources>::"
        metrics = "<" + PAINT + "Fonts as xp_ffi::app::files::presentation::Metrics>::"
        labels += "window" if warm else "height"
        metrics += "prewarm" if warm else "height"
        bind(content, labels, "rust/crates/xp-ffi/src/app/files/presentation.rs: Labels")
        bind(labels, metrics, "rust/crates/xp-ffi/src/app/files/device/paint.rs: Metrics for Fonts")
        path += [build, "xp_ui::list::view_rows", content, labels, metrics]
        if warm:
            path += chain[chain.index("xp_sd_font_prewarm"):]
        else:
            fit = "<xp_ffi::app::text_fit::Fit>::"
            path += ["<xp_ffi::app::abi::Resources>::wrapped_height", fit + "box_line",
                     fit + "next_line", fit + "fits", fit + "measure", "<xp_ffi::text_run::Run>::width_styled"]
            path += chain[chain.index("xp_native_width")+1:]
    elif kind.startswith("theme-"):
        sample = "<" + PAINT + "Fonts>::sample"
        path.append(sample)
        if kind == "theme-safe-area":
            # The row sampler now calls this leaf directly. Keep the same
            # path to the physical bezel, without an indirect-edge binding.
            path += ["xp_files_area", one("UITheme::getContentArea(")]
        else:
            path += ["<xp_ffi::app::epub::children::physical::Physical>::sample_theme",
                     "<xp_ui::reader_chrome::runtime::ThemeFacts>::compose" if kind == "theme-compose"
                     else "<xp_ffi::app::abi::Resources>::line_height"]
    elif kind in ("capacity", "growth-allocation", "build"):
        path.append(build)
        if kind != "build":
            path.append("<xp_ffi::app::row_presenter::Commands>::reserve")
        if kind == "growth-allocation":
            path += allocation("xp_ui::scene::Command") + chain[chain.index("heap_caps_malloc_base"):]
    elif kind == "publish":
        path.append("<xp_ui::model::ListState>::publish")
    elif kind == "stale-repaint":
        path.append("xp_ffi::app::request_update")
    elif kind in ("reject", "current-revision"):
        proof.setdefault("inlined Files publication", {})[label] = render
    else:
        # Header and row resources use the same physical list freeze as the
        # other reader lists. Keep their full native paint and error tails.
        return False
    chain[4:] = path
    return True


def allocation(element):
    return [f"<alloc::vec::Vec<{element}>>::try_reserve_exact", "<alloc::raw_vec::RawVecInner>::try_reserve_exact",
            "<alloc::raw_vec::RawVecInner>::finish_grow", "heap_caps_malloc"]


def additional_routes(routes, one, bind, dispatcher):
    """Check picker result delivery, clipping of a wrapped row and replay."""
    def add(name, path, task="render"):
        assert name not in routes
        routes[name] = dict(task=task, segments=path, notes="Files session: " + name)

    render = routes["native-filebrowser-build"]["segments"][:5]
    for name in ("theme", "button-glyph-error--guarded-emit", "wrapped-1-glyph-error--guarded-emit",
                 "wrapped-2-glyph-error--guarded-emit"):
        menu = routes["owned-menu-popup-" + name]["segments"]
        request = "xp_ffi::app::epub::option_popup::rows::submit"
        # The popup is drawn above the frame of the list, as in a reader list.
        assert menu[menu.index(request)+1] == popups.ABOVE
        add("files-popup-" + name, render + ["xp_ffi::app::epub::option_popup::file_options"]
            + menu[menu.index(request):])

    measure = routes["native-filebrowser-measure-sd-open"]["segments"]
    height = next(i for i,n in enumerate(measure) if n.endswith("presentation::Metrics>::height"))
    split = measure[height].removesuffix("height") + "split"
    bind(measure[height-1], split, "rust/crates/xp-ffi/src/app/files/presentation.rs: Labels::height")
    fit = "<xp_ffi::app::text_fit::Fit>::"
    add("files-split-sd-open", measure[:height] + [split, fit + "wrap"] + measure[measure.index(fit + "next_line"):])
    rows = "xp_reader_list_kept_rows"
    closure, _ = kept_routes.RECORDED[rows]
    bind(kept_routes.LEND, closure, "rust/crates/xp-ffi/src/app/scene/kept_list.rs: lend_recorded")
    nav = [rows, kept_routes.LEND, closure, kept_routes.ReaderLists.ROOT, PAINT + "replay"]
    add("files-replay-sd-open", nav + measure[measure.index("xp_ffi::app::files::presentation::build"):])
    returned = "<xp_ffi::app::updates::Screen as xp_ffi::app::Session>::returned"
    bind(dispatcher, returned, "rust/crates/xp-ffi/src/app/updates/mod.rs: Session::returned", via=DELIVER)
    dialog = routes["filebrowser-delete-xp_clippings_p17_p18_delete_for_path"]["segments"]
    add("files-picker-result", dialog[:dialog.index(dispatcher)+1] + [
        returned, "<xp_ffi::app::updates::Screen>::picked",
        "<xp_ffi::app::updates::Screen>::validate", "xp_ffi::web_jobs::flash::validate"], "loop")
