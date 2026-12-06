use super::picker::copy_selected;
use std::{cell::Cell, io::Cursor};

#[test]
fn selected_file_import_checks_size_and_honors_cancellation_between_reads() {
    let bytes = vec![0x51; super::MAX_CHUNK_BYTES + 19];
    let mut output = Vec::new();
    copy_selected(
        Cursor::new(&bytes),
        bytes.len(),
        || false,
        |offset, chunk| {
            assert_eq!(offset, output.len());
            output.extend_from_slice(chunk);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(output, bytes);
    assert!(
        copy_selected(
            Cursor::new(&bytes),
            bytes.len() - 1,
            || false,
            |_, _| Ok(())
        )
        .is_err()
    );
    assert!(
        copy_selected(
            Cursor::new(&bytes),
            bytes.len() + 1,
            || false,
            |_, _| Ok(())
        )
        .is_err()
    );

    let writes = Cell::new(0);
    let result = copy_selected(
        Cursor::new(&bytes),
        bytes.len(),
        || writes.get() == 1,
        |_, _| {
            writes.set(writes.get() + 1);
            Ok(())
        },
    );
    assert!(result.is_err());
    assert_eq!(writes.get(), 1);
}
