"""Rebind the frozen Library paths to the shared Session and row presenter."""

from files_rebind import DELIVER, HEADER, PREPARE
import list_frame

MODULE = "xp_ffi::app::library_list::"
VISIT = MODULE + "session::"
SESSION = "<" + VISIT + "Screen as xp_ffi::app::Session>::"
SCREEN = "<" + VISIT + "Screen>::"
PAINT = VISIT + "paint::"
SOURCE = "rust/crates/xp-ffi/src/app/library_list/session.rs: Session for Screen"


def rebind_library(routes, one, bind, proof, library_open, blocks):
    # Files and Library go through the same owner, publication, plan recorder,
    # text rasterizer and option popup. Borrow their already rebound tails.
    def files(kind):
        return routes["native-filebrowser-" + kind]["segments"]

    render = files("build")[:4] + [SESSION + "render"]
    bind(render[-2], render[-1], SOURCE)
    present = render + [PAINT + "present"]
    build = present + ["<" + PAINT + "Frame>::build"]
    input_path = files("admission")[:6] + [SESSION + "input"]
    bind(input_path[-2], input_path[-1], SOURCE)
    bind(DELIVER, SESSION + "returned", SOURCE)
    for label, route in list(routes.items()):
        chain = route["segments"]
        if not any("LibraryListActivity" in n for n in chain):
            continue
        if label.startswith("library-delete-"):
            other = routes[label.replace("library-", "filebrowser-")]["segments"]
            i = other.index(DELIVER)
            chain[:] = other[:i+1] + [SESSION + "returned", MODULE + "xp_library_list_remove"] + other[i+3:]
        elif label.startswith("r2-native-parent-handler-1"):
            other = routes[label.replace("handler-1", "handler-0")]["segments"]
            if "__ssprint_r" in label:
                # The filter no longer prints. Charge the rebuild status from
                # a confirmed delete and retain the full guarded logging tail.
                status = one("XP_LIBRARY_PHYSICAL::{lambda(XpLibraryStats")
                bind(SCREEN + "rebuild", status, SOURCE)
                tail = next(i for i,n in enumerate(chain) if n.startswith("logPrintf("))
                other = other[:other.index(DELIVER)+2] + [SCREEN + "rebuild", status] + chain[tail:]
            i = other.index(DELIVER)
            chain[:] = other[:i+1] + [SESSION + "returned"] + other[i+2:]
            if "tlsf_malloc" in label:
                chain.insert(i+2, "<xp_ffi::app::resources::Text>::assign")
        elif label.startswith(("r3-native-library-", "r3-rejected-library-")):
            path = input_path + [SCREEN + "choose", SCREEN + "confirm"]
            if "rejected" in label:
                i = next(i for i,n in enumerate(chain) if n.startswith("HalStorage::openFileForRead("))
                path.extend([SCREEN + "open", MODULE + "xp_library_list_open", library_open])
            else:
                i = chain.index("xp_app_dialog_push")
            chain[:] = path + chain[i:]
        elif label.startswith("native-library-theme-"):
            kind = label.removeprefix("native-library-")
            if kind == "theme-safe-area":
                layout = one("XP_LIBRARY_PHYSICAL::{lambda(XpUiLibraryLayout")
                bind(build[-1], layout, "LibraryPhysical.cpp: XP_LIBRARY_PHYSICAL.layout")
                chain[:] = build + [layout, one("UITheme::getContentArea(")]
            else:
                chain[:] = build + [PAINT + "theme"] + files(kind)[7:]
        else:
            kind = label.removeprefix("native-librarylist-")
            assert kind != label
            if kind.startswith("measure-"):
                other = files(kind)
                loan = one("<" + PAINT + "Loan as ", ">::height")
                bind(other[8], loan, "session/paint.rs: Resources for Loan")
                chain[:] = build + other[7:9] + [loan] + other[11:]
            elif kind in ("build", "growth-allocation", "capacity"):
                chain[:] = build + files(kind)[7:]
            elif kind in ("failed-back", "admission", "retry-request"):
                target = files(kind)[7].replace("home::file::", "home::library::")
                chain[:] = input_path + [target]
            elif kind in ("publish", "reject", "current-revision", "stale-repaint"):
                chain[:] = present + files(kind)[6:]
            else:
                path = present + ["<" + PAINT + "Target>::prepare"]
                if kind.startswith("header"):
                    j = next(i for i,n in enumerate(chain) if n.startswith("LibraryListActivity::paintHeader("))
                    # The Rust header paints each label after the controls.
                    # Charge the wrapped SD path and the ordinary glyph error path.
                    text = "xp_ffi::app::text_paint::"
                    run = "<xp_ffi::text_run::Run>::"
                    fit = "<xp_ffi::app::text_fit::Fit>::"
                    tail = [text + "paint", text + "draw"]
                    if "xp_native_width" in chain[j:]:
                        tail += [fit + "wrap", fit + "truncate", fit + "measure", run + "width_styled"]
                        tail += chain[chain.index("xp_native_width", j)+1:]
                    elif "xp_native_draw_pixels" in chain[j:]:
                        tail += [run + "paint_styled"] + chain[chain.index("xp_native_draw_pixels", j)+1:]
                    else:
                        tail = ["xp_native_header_actions"]
                    chain[:] = path + PREPARE + HEADER + tail
                else:
                    chain[:] = path + files(kind)[7:]

    def add(name, path, task="render"):
        assert name not in routes
        routes[name] = dict(task=task, segments=path, notes="Library session: " + name)

    owner = routes["r3-create-owner-allocate"]["segments"]
    add("library-create-owner-allocate", owner[:owner.index("<xp_ffi::app::App>::create")+1]
        + [VISIT + "create"] + owner[owner.index("heap_caps_malloc"):], task="loop")

    for label, row in list(routes.items()):
        if label.startswith("files-popup-"):
            tail = row["segments"][5:]
            add(label.replace("files-", "library-"), render + tail)
    # Rechecking the list for an option popup uses the same header recorder against
    # the saved sample.
    head = routes["native-librarylist-header-truncate-sd-open"]["segments"]
    popup = routes["library-popup-theme"]["segments"]
    question = proof["popup question"]
    add("library-popup-header-truncate-sd-open", popup[:popup.index(question[0])] + question[:question.index(list_frame.LEND)]
        + ["xp_ffi::app::scene::list::layered::reproduce"] + head[head.index(PREPARE[2]):])
    measure = routes["native-librarylist-measure-sd-open"]["segments"]
    fit = "<xp_ffi::app::text_fit::Fit>::"
    add("library-split-sd-open", measure[:10] + [fit + "wrap"] + measure[measure.index(fit + "next_line"):])
    nav = routes["files-replay-sd-open"]["segments"][:4]
    add("library-replay-sd-open", nav + ["<" + PAINT + "Navigation>::replay",
        "<" + PAINT + "Replay>::prepare"] + measure[6:])
