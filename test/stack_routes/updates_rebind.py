"""Follow the four update screens from their Session dispatch to the original leaves."""
import json
from pathlib import Path

import list_frame
from plugin_catalog_rebind import ENGINE, TRANSFER, NATIVE_PROGRESS, progress_tail

SESSION = "<xp_ffi::app::updates::Screen as xp_ffi::app::Session>::"
OWNER = "<xp_ffi::app::updates::Screen>::"
PAINT = "xp_ffi::app::updates::paint::"
SOURCE = "rust/crates/xp-ffi/src/app/updates/mod.rs: impl Session for Screen"
LOOP = "<xp_ffi::app::App>::activity_loop"


def entry(chain, bind):
    bind(LOOP, SESSION + "input", SOURCE)
    return chain[:chain.index(LOOP)+1] + [SESSION + "input", OWNER + "dispatch"]


def deepest(functions, start, tail):
    """The direct path with the most stack from `start` into the first function of `tail` that it reaches."""
    frame = {name: row.get("frame") or 0 for name, row in functions.items()}
    outgoing = lambda name: [call["name"] for call in functions[name]["calls"]]
    for i, name in enumerate(tail):
        if {start, name} <= set(functions) and (path := list_frame.deepest(start, name, outgoing, frame)):
            return path + tail[i + 1:]
    raise ValueError(f"{start} reaches none of {tail}")


def screen(chain, label, routes, one, bind, blocks, functions):
    if label.startswith("o4b-definition-render-deep-"):
        # The update screens left the shared raster. Take its deepest resource target that remains.
        for i, n in enumerate(chain):
            if n.startswith("UpdateUiActivity::rustResources("):
                targets = json.loads((Path(__file__).parent / "data/dispatch.json").read_text())[chain[i-1]]["targets"]
                paths = []
                for target in targets:
                    try:
                        paths.append(deepest(functions, target, chain[i+1:]))
                    except ValueError:
                        pass  # This target writes no log.
                chain[i:] = max(paths, key=lambda path: sum(functions[n].get("frame") or 0 for n in path if n in functions))
                bind(chain[i-1], chain[i], "dispatch.json: resource targets of the shared raster")
                break
        return False
    if not label.startswith("native-update"):
        return False
    if LOOP in chain:
        path = entry(chain, bind)
        if label.endswith("retry-request"):
            path.append("xp_ffi::app::request_update")
        elif label.endswith("failed-back"):
            path.append("<xp_ui::updates::state::State>::input")
        chain[:] = path
        return True
    bind("xp_app_render", SESSION + "render", SOURCE)
    draw = chain[:chain.index("xp_app_render")+1] + [SESSION + "render", OWNER + "draw"]
    build = draw + [OWNER + "build"]
    if "xp_ui_updates_view" in chain:
        chain[:] = build + ["xp_ui::updates::ffi::build"] + chain[chain.index("xp_ui_updates_view")+1:]
        if "xp_native_width" in chain:
            height = PAINT + "height"
            host = one("<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>::height")
            via = [k for k in blocks if k.startswith("OUTLINED_FUNCTION_") and
                   f"<{k}>" in blocks[height] and f"<{host}>" in blocks[k]]
            j = next(i for i,n in enumerate(chain) if n.startswith("UpdateUiActivity::resources("))
            bind(chain[j-1], height, "updates/paint.rs: Services.rows.height")
            suffix = routes["owned-menu-measure-sd-open"]["segments"]
            chain[j:chain.index("xp_native_width")] = [height, *via, host] + suffix[
                suffix.index("<xp_ffi::app::abi::Resources>::wrapped_height"):suffix.index("xp_native_width")]
    elif label.endswith("allocation"):
        prepare = "<xp_ffi::app::updates::content::View>::prepare"
        # Keep the C decimal formatter and the entire original malloc
        # suffix. Do not accept a shorter path through a row reserve.
        chain[:] = build + deepest(functions, prepare, ["snprintf"]) + chain[chain.index("snprintf")+1:]
    elif label.endswith("release-text"):
        # Resolve the destructor through every outlined body to the
        # allocator. Any ambiguous tail needs a new linked proof.
        drop = "core::ptr::drop_glue::<xp_ffi::app::updates::buffers::Label>"
        import re
        chain[:] = draw + [drop]
        while chain[-1] not in ("cfree", "heap_caps_free"):
            fn = chain[-1]
            jumps = re.findall(r"\b(?:j|jr)\s+(?:[^\n]*?# )?[0-9a-f]+ <([^+\n]+)>$", blocks[fn], re.M)
            tail, = jumps + [e["name"] for e in functions[fn]["calls"]]
            assert tail not in chain
            chain.append(tail)
        if chain[-1] == "cfree":
            chain.append("heap_caps_free")
    elif label.endswith("refresh"):
        refresh = one("rustAppResources(", "::{lambda(unsigned char)#1}::_FUN")
        bind(draw[-1], refresh, "updates/paint.rs: app.resources.refresh")
        chain[:] = draw + [refresh, chain[-1]]
    elif label.endswith(("publish", "current-revision")):
        chain[:] = draw + ["xp_ui::updates::ffi::publish"]
    elif label.endswith("reject"):
        reject = "<xp_ffi::app::updates::model::Model>::reject"
        if reject in blocks:
            chain[:] = draw + [reject]
        else:
            # LLVM can fold Model::reject into Screen::draw. Witness both
            # the cleared ready flag and the reset pending effect between
            # unlend and unlock. Their stack is charged in the draw frame.
            import re
            failures = [part.split("<xp_update_unlock>", 1)[0]
                        for part in blocks[draw[-1]].split("<core::ptr::drop_glue::<xp_ffi::app::updates::buffers::Label>>")[1:]]
            assert any(re.search(r"\bsb\s+zero,164\((\w+)\)", part) and re.search(r"\bsw\s+zero,328\((\w+)\)", part)
                       for part in failures)
            chain[:] = draw
    elif label.endswith("stale-repaint"):
        chain[:] = draw + ["xp_ffi::app::request_update"]
    else:
        assert "xp_ui_render" in chain, label
        leaf, _ = list_frame.SCREENS["Update"]
        bind(list_frame.SCENE, leaf, "rust/crates/xp-ffi/src/ui_plan.rs (recorder.resource)")
        chain[:] = draw + [PAINT + "replay::install", *list_frame.RECORDING] + deepest(
            functions, leaf, chain[chain.index("xp_ui_render") + 1:])
    return True


def http(routes, bind, proof):
    source = "rust/crates/xp-ffi/src/app/catalog/shell/transfer.rs: update_get"
    recorded = {}
    for label, row in routes.items():
        chain = row["segments"]
        if not label.startswith("http-") or not any(n.startswith("UpdateUiActivity::") for n in chain):
            continue
        recorded[label] = chain[:]
        path = entry(chain, bind) + [OWNER + "action"]
        if "xp_ota_install" in chain:
            path.extend([OWNER + "install", OWNER + "install_job", "xp_ota_install", TRANSFER + "ota_fetch"])
            bind("xp_ota_install", path[-1], "updates/jobs.rs: job.api.fetch")
        else:
            assert any(n.startswith("FontDownloadActivity::") for n in chain)
            path.extend([OWNER + "download", TRANSFER + "font_get"])
        tail = chain[chain.index(ENGINE):]
        for i, name in enumerate(tail):
            if name == NATIVE_PROGRESS:
                progress = TRANSFER + "font_get::progress"
                bind(tail[i-1], progress, source)
                rest = tail[i+2:]
                via = progress_tail(rest)
                tail[i:] = [progress, *via]
                break
            if name.startswith("(anonymous namespace)::sink("):
                # OTA consumes image bytes directly, with no std::function wrapper.
                receive = TRANSFER + "ota_fetch::receive"
                bind(tail[i-1], receive, source)
                bind(receive, "xp_ffi::ota::image_chunk", "ota.rs: xp_ota_install")
                tail[i:] = [receive, "xp_ffi::ota::image_chunk"]
                break
            if name.startswith("(anonymous namespace)::headerAt("):
                bind(tail[i-1], TRANSFER + "no_headers", source)
                tail[i:] = [TRANSFER + "no_headers"]
                break
        chain[:] = path + [TRANSFER + "update_get", *tail]
    assert len(recorded) == 114, len(recorded)
    proof["updates replaced HTTP paths"] = recorded

    # These two HttpDownloader shims had previously remained linked for
    # updates. OPDS has no progress slot, and the catalog header adapters
    # each read their own Rust storage (the two shell thunks can fold).
    for label, row in routes.items():
        chain = row["segments"]
        if not label.startswith("http-"):
            continue
        for i, name in enumerate(chain):
            if name == NATIVE_PROGRESS:
                assert chain[-1] == name and any("load_cover" in n for n in chain)
                chain.pop()
                break
            if name.startswith("(anonymous namespace)::headerAt("):
                if any("http_transfer::opds::Http" in n for n in chain):
                    target = "xp_ffi::http_transfer::opds::header_at"
                else:
                    assert any("install_file" in n for n in chain)
                    target = TRANSFER + "header_at::<xp_ffi::app::catalog::hub::Hub>"
                bind(chain[i-1], target, "http_transfer/opds.rs and catalog/shell/transfer.rs: header_at")
                chain[i:] = [target]
                break
