"""Qualify JSON-owner edges against the linked firmware."""
import re


def clipping_page(spec, frames, blocks, edges, instruction):
    page = 'xp_clipping_json_page'
    if page not in frames:
        return {}
    guards_found = [name for name in frames if 'clippings_facade::with::' in name and '::xp_clipping_json_page::' in name]
    guard, = guards_found or [page]
    apply, = [name for name in frames if 'clippings::Store<' in name and name.endswith('>>::apply_remote')]
    old = 'xp_clippings_p18_apply_remote'
    guards = {edge['callee']: edge for edge in edges if edge['caller'] == old}
    assert len(guards) == 2
    for target, prior in guards.items():
        offset = 132 if 'lambda()#3' in target else 108
        # XpAppRuntime.render_owned_by_current_task_retire_p18 / render_lock.
        witness = re.search(rf'lw\s+(\w+),{offset}\(\w+\)\n[^\n]*\bjalr\s+\1\b', blocks[guard])
        assert witness, (guard, offset)
        edges.append(dict(caller=guard, callee=target, kind=prior['kind'],
                          source=prior['source'], mechanism=witness[0]))
    receipt = {}
    for label, row in spec['routes'].items():
        chain = row['segments']
        if old not in chain:
            continue
        i = chain.index(old)
        assert chain[i - 1].startswith('ClippingStoreFacade::applyRemote(')
        tail = chain[i + 1:i + 2]
        path = [chain[i - 2], page, *guards_found]
        if not tail or tail[0] not in guards:
            path.append(apply)
        receipt[label] = [instruction(a, b) for a, b in zip(path, path[1:])]
        if tail and tail[0] not in guards:
            error = apply.removesuffix("apply_remote") + "error"
            if tail[0].endswith("::log") and error in frames:
                receipt[label].append(instruction(apply, error))
                path.append(error)
            receipt[label].append(instruction(path[-1], tail[0]))
        chain[i - 1:i + 1] = path[1:]
    assert receipt
    return receipt


def bookmark_codec(spec, frames, instruction):
    if 'xp_store_input' not in frames:
        return {}
    receipt = {}
    reader = 'xp_core::json::reader::'
    select = reader + 'parse::<hifijson::SliceLexer, xp_ffi::json::Select>'
    string = reader + 'string::<xp_core::json::reader::Input<hifijson::SliceLexer>, xp_ffi::json::Select>'
    unit = reader + 'string_unit::<xp_core::json::reader::Input<hifijson::SliceLexer>>'
    lexical = [select, string, unit, 'core::str::converts::from_utf8']
    document = select.replace("::parse::", "::document::")
    if document in frames:
        lexical.insert(0, document)
    for label, row in spec['routes'].items():
        steps = row['segments']
        # bookmarks/encode.rs uses with_state for both sizing and emission.
        for i, step in enumerate(steps):
            if '>::with_bookmarks::' in step:
                owner, = [n for n in frames if n.startswith('xp_ffi::app::bookmarks::encode::with_state::<xp_ffi::app::bookmarks::keyboard_name::') and n.endswith('>')]
                prefix = ['<xp_ffi::app::epub::EpubSession>::prepare_bookmarks', owner]
                end = i + 1
                if steps[end].startswith('xp_ffi::app::bookmarks::encode::visit::'):
                    visit = steps[end].replace('::encode::encode<', '::encode::with_state<')
                    if visit in frames:
                        prefix.append(visit)
                    end += 1
                steps[i:end] = prefix
                break
        for i, old in enumerate(steps):
            if old in frames:
                continue
            tail = steps[i + 1:]
            if old.startswith('xp_ffi::app::bookmarks::encode::string::<'):
                args = old.split('::<', 1)[1].replace('::encode::encode<', '::encode::with_state<')
                args = '::<xp_ffi::app::bookmarks::Error, &mut ' + args
                replacement = ['xp_core::json::write_string' + args, 'xp_core::json::write_content' + args]
            elif old.startswith('xp_ffi::app::bookmarks::number::'):
                names = {'float': 'format_float', 'integer': 'integer', 'append_integer': 'append_integer'}
                replacement = ['xp_core::json::number::' + names[n.split('::')[-1]] for n in steps[i:]]
                if replacement[0].endswith("::format_float") and "xp_core::json::number::float" in frames:
                    replacement.insert(0, "xp_core::json::number::float")
                tail = []
            elif old.startswith('xp_ffi::app::bookmarks::json::elements::<'):
                # decode is inlined in read_bookmarks. Select the corresponding
                # typed value, number or full document validation continuation.
                if not tail:
                    replacement = ['xp_ffi::saved_json::parse', '<xp_ffi::json::Value>::parse', *lexical]
                elif tail[-1].endswith('::required'):
                    replacement = ['<xp_ffi::json::Value>::member', *lexical]
                    tail = []
                elif tail[-1].endswith('::parse_number::parse'):
                    replacement = ['xp_ffi::app::bookmarks::decode::unsigned', '<xp_ffi::json::Value>::coerced_number']
                    if "xp_ffi::app::bookmarks::decode::number" in frames:
                        replacement.insert(1, "xp_ffi::app::bookmarks::decode::number")
                    tail = []
                elif tail[-1].endswith('::json::member'):
                    replacement = ['<xp_ffi::json::Value>::member', *lexical]
                    tail = []
                else:
                    replacement = []
            else:
                continue
            if tail and tail[0] == '<alloc::vec::Vec<u8>>::extend_from_slice':
                closure = owner + '::{closure#5}'
                if closure in frames:
                    thunk, = [n for n in frames if n.startswith('<&mut xp_ffi::app::bookmarks::encode::with_state<') and n.endswith('::call_mut')]
                    replacement.extend([thunk, closure])
            changed = [steps[i - 1], *replacement, *tail[:1]]
            receipt[label] = [instruction(a, b) for a, b in zip(changed, changed[1:])]
            steps[i:] = replacement + tail
            break
    return receipt


def file_operations(spec, instruction, functions):
    receipt = {}
    for label, row in spec['routes'].items():
        steps = row['segments']
        for i, step in enumerate(steps):
            if step.startswith('clippingSync::run(') and step not in functions:
                owner, = [n for n in functions if n.startswith('syncEngine::syncExtensions(')]
                steps[i] = owner
        if label.startswith(('sync-enter-xp_clippings_p18_', 'sync-wifi-return-xp_clippings_p18_')):
            i, = [j for j, name in enumerate(steps) if name.startswith('ClippingStoreFacade::')]
            target = steps[i + 1]
            assert target.startswith('xp_clippings_p18_')
            assert steps[i - 1].startswith(('clippingSync::run(', 'syncEngine::syncExtensions('))
            steps[i - 1] = '<xp_ffi::app::epub::manual_sync::ManualSync>::extensions'
            path = [steps[i - 1], 'xp_sync_clippings']
            if target == 'xp_clippings_p18_apply_remote':
                # clipping_page verifies the rest of this path, including both render guards.
                steps.insert(i, path[-1])
            else:
                if target in {'xp_clippings_p18_next_deletion', 'xp_clippings_p18_finish_deletions',
                              'xp_clippings_p18_count', 'xp_clippings_p18_copy_row', 'xp_clippings_p18_read_text'}:
                    path.append('<xp_ffi::app::clippings_facade::transfer::Transfer>::upload')
                path.append(target)
                steps[i:i + 1] = path[1:-1]
            receipt[label] = [instruction(a, b) for a, b in zip(path, path[1:])]
        elif label.startswith(('web-move-', 'web-rename-', 'webdav-')) and 'xp_clippings_p17_p18_move_book' in steps:
            # Both request handlers now borrow the app store directly.
            end = steps.index('xp_clippings_p17_p18_move_book')
            if 'xp_dav_handle' in steps:
                path = ['xp_dav_handle', 'xp_ffi::web_jobs::dav::transfer']
            else:
                path = ['xp_web_files', '<xp_ffi::web::Request>::move_file']
            path.append('xp_ffi::app::clippings_facade::move_web_book')
            receipt[label] = [instruction(a, b) for a, b in zip(path, path[1:])]
            steps[steps.index(path[0]):end + 1] = path
        elif 'xp_web_files' in steps:
            i = steps.index('xp_web_files')
            if steps[i + 1:i + 2] == ['<xp_ffi::web::Request>::book']:
                operation = 'delete_item' if label.startswith('web-delete-') else 'move_file'
                via = '<xp_ffi::web::Request>::' + operation
                receipt[label] = [instruction(steps[i], via), instruction(via, steps[i + 1])]
                steps.insert(i + 1, via)
    return receipt


def baseline_kind(rows, baseline, kind):
    if rows.keys() == baseline.keys():
        return kind
    # The old audit stopped at the DOM entry frame. Compare each new complete
    # continuation against that smaller bound, so growth still requires 800 B.
    roots = {r["root"] for r in rows.values()}
    assert len(roots) == 1 and set(baseline) == {"entry"}
    root, = roots
    if root == "xp_ffi::settings::wire::get_number":
        assert set(rows) == {"returning"}
    else:
        assert root in {"xp_store_input", "xp_store_output_finish", "xp_ffi::settings::wire::put"}
        assert set(rows) == {"returning", "fatal"}
    return "entry"
