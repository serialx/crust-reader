#![forbid(unsafe_code)]
use super::alloc::vec::Vec;
use super::{number, Error, Record};

pub fn encode<N: AsRef<[u8]>>(records: &[Record<N>]) -> Result<Vec<u8>, Error> {
    with_state(records, &[], b"", &[])
}

pub(crate) fn with_state<N: AsRef<[u8]>>(
    records: &[Record<N>],
    synced: &[bool],
    account: &[u8],
    deleted: &[[u8; 16]],
) -> Result<Vec<u8>, Error> {
    // Six bytes per input byte covers every escape; 192 covers keys, punctuation
    // and five numeric values. Both this bound and the exact count are checked.
    let mut bound = 64 + account.len() * 6 + deleted.len() * 19;
    for row in records {
        if row.name.as_ref().len() > 128 {
            return Err(Error::NameTooLong);
        }
        let strings = row
            .xpath
            .bytes()
            .len()
            .checked_add(row.summary.bytes().len())
            .and_then(|n| n.checked_add(row.name.as_ref().len()))
            .and_then(|n| n.checked_mul(6))
            .and_then(|n| n.checked_add(192))
            .ok_or(Error::Size)?;
        bound = bound.checked_add(strings).ok_or(Error::Size)?;
    }
    let mut length = 0usize;
    visit(records, synced, account, deleted, &mut |bytes| {
        length = length.checked_add(bytes.len()).ok_or(Error::Size)?;
        Ok(())
    })?;
    if length > bound || length > 50000 {
        return Err(Error::Size);
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(length)
        .map_err(|_| Error::Allocation)?;
    visit(records, synced, account, deleted, &mut |bytes| {
        // The first pass covered these same immutable rows. Never grow here.
        if bytes.len() > length - result.len() {
            return Err(Error::Size);
        }
        result.extend_from_slice(bytes);
        Ok(())
    })?;
    Ok(result)
}

fn visit<N: AsRef<[u8]>>(
    records: &[Record<N>],
    synced: &[bool],
    account: &[u8],
    deleted: &[[u8; 16]],
    emit: &mut impl FnMut(&[u8]) -> Result<(), Error>,
) -> Result<(), Error> {
    emit(b"{\"bookmarks\":[")?;
    let mut buffer = [0u8; 32];
    for (index, row) in records.iter().enumerate() {
        if index != 0 {
            emit(b",")?;
        }
        emit(b"{\"xpath\":")?;
        xp_core::json::write_string(row.xpath.bytes(), &mut *emit)?;
        emit(b",\"percentage\":")?;
        emit(number::float(row.percentage, &mut buffer))?;
        emit(b",\"summary\":")?;
        xp_core::json::write_display(row.summary.bytes(), &mut *emit)?;
        if !row.name.as_ref().is_empty() {
            emit(b",\"name\":")?;
            let bytes = row.name.as_ref();
            let mut display = [0; 128];
            let size = xp_core::utf8::display_prefix(bytes, &mut display, bytes.len() == 128);
            xp_core::json::write_string(&display[..size], &mut *emit)?;
        }
        emit(b",\"si\":")?;
        emit(number::integer(u64::from(row.spine), &mut buffer))?;
        emit(b",\"pc\":")?;
        emit(number::integer(u64::from(row.page_count), &mut buffer))?;
        emit(b",\"pp\":")?;
        emit(number::integer(u64::from(row.page), &mut buffer))?;
        if let Some(offset) = row.visible_offset {
            emit(b",\"vo\":")?;
            emit(number::integer(u64::from(offset), &mut buffer))?;
        }
        if synced.get(index) == Some(&true) {
            emit(br#","sy":true"#)?;
        }
        emit(b"}")?;
    }
    emit(b"]")?;
    if !account.is_empty() {
        emit(br#","acct":"#)?;
        xp_core::json::write_string(account, &mut *emit)?;
    }
    if !deleted.is_empty() {
        emit(br#","del":["#)?;
        for (index, id) in deleted.iter().enumerate() {
            if index != 0 {
                emit(b",")?;
            }
            xp_core::json::write_string(id, &mut *emit)?;
        }
        emit(b"]")?;
    }
    emit(b"}")
}
