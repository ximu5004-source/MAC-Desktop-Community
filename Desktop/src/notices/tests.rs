use super::{remaining, remove_batch, requested};
use crate::system::Notice;
use std::cell::{Cell, RefCell};

fn notice(id: u32, created: i64) -> Notice {
    Notice {
        id,
        name: "App".into(),
        target: None,
        title: "Title".into(),
        text: String::new(),
        created,
    }
}

#[test]
fn requested_and_remaining_match_notice_id_and_creation_time() {
    let entries = [notice(7, 100), notice(7, 200), notice(8, 300)];
    let keys = requested(&entries, Some(7));

    assert_eq!(keys, vec![(7, 100), (7, 200)]);
    assert_eq!(remaining(&entries, &[(7, 200)]), 1);
}

#[test]
fn remove_batch_clears_all_selected_notices_and_preserves_arrivals() {
    let initial = vec![notice(1, 100), notice(2, 200)];
    let keys = requested(&initial, None);
    let current = RefCell::new(initial);
    let removed = RefCell::new(Vec::new());
    let arrival = notice(3, 300);

    let result = remove_batch(
        &keys,
        |id| {
            removed.borrow_mut().push(id);
            current.borrow_mut().retain(|entry| entry.id != id);
            if id == 2 {
                current.borrow_mut().push(arrival.clone());
            }
        },
        || Ok(current.borrow().clone()),
    )
    .expect("reading current notices");

    assert_eq!(removed.borrow().as_slice(), &[1, 2]);
    assert_eq!(result, vec![arrival]);
    assert_eq!(remaining(&result, &keys), 0);
}

#[test]
fn remove_batch_clears_one_selected_notice_and_preserves_others_and_arrivals() {
    let initial = vec![notice(1, 100), notice(2, 200)];
    let keys = requested(&initial, Some(1));
    let current = RefCell::new(initial);
    let removed = RefCell::new(Vec::new());
    let arrival = notice(3, 300);

    let result = remove_batch(
        &keys,
        |id| {
            removed.borrow_mut().push(id);
            current.borrow_mut().retain(|entry| entry.id != id);
            current.borrow_mut().push(arrival.clone());
        },
        || Ok(current.borrow().clone()),
    )
    .expect("reading current notices");

    assert_eq!(removed.borrow().as_slice(), &[1]);
    assert_eq!(result, vec![notice(2, 200), arrival]);
    assert_eq!(remaining(&result, &keys), 0);
}

#[test]
fn remove_batch_rereads_after_a_partial_removal() {
    let entries = [notice(1, 100), notice(2, 200)];
    let keys = requested(&entries, None);
    let read_count = Cell::new(0);
    let arrival = notice(3, 300);

    let result = remove_batch(
        &keys,
        |_| {},
        || {
            let read = read_count.get() + 1;
            read_count.set(read);
            if read == 1 {
                Ok(vec![notice(2, 200), arrival.clone()])
            } else {
                Ok(vec![arrival.clone()])
            }
        },
    )
    .expect("reading notices after retry");

    assert_eq!(read_count.get(), 2);
    assert_eq!(result, vec![arrival]);
}

#[test]
fn remove_batch_propagates_an_error_from_the_reread() {
    let entries = [notice(1, 100), notice(2, 200)];
    let keys = requested(&entries, None);
    let read_count = Cell::new(0);

    let result = remove_batch(
        &keys,
        |_| {},
        || {
            let read = read_count.get() + 1;
            read_count.set(read);
            if read == 1 {
                Ok(vec![notice(2, 200)])
            } else {
                Err("reread failed".into())
            }
        },
    );

    assert_eq!(read_count.get(), 2);
    assert_eq!(result, Err("reread failed".into()));
}
