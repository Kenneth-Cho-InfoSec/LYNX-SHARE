//! Translation of `undo190sp_cowvector_copies_and_shares` from `tests/Undo190spTests.inc`,
//! against the public CowVector API.
//! The C++ writes through `a[0] = 9`; the Rust `IndexMut` goes through the read-only `access` path,
//! so the test uses `edit()`, the documented write path (the sharing assertions are unchanged).
//! Skipped: the later history / byte-count cases (they need SongBytes' internals).

use lynx_core::cowvector::{CowVector, ShareCopies};

#[test]
fn undo190sp_cowvector_copies_and_shares() {
    let mut a: CowVector<i32> = CowVector::from_vec(vec![1, 2, 3]);
    let deep = a.clone(); // (no scope: a copy of its own, as std::vector)
    assert!(!deep.shares_with(&a) && deep == a);
    let mut shared;
    {
        let _scope = ShareCopies::new();
        shared = a.clone();
    }
    assert!(shared.shares_with(&a) && a.is_shared());
    a.edit()[0] = 9; // (the first change copies the buffer for `a`)
    assert!(!shared.shares_with(&a));
    assert_eq!(shared.vec(), &[1, 2, 3][..]);
    assert_eq!(a.vec(), &[9, 2, 3][..]);
    assert!(!a.is_shared() && !shared.is_shared());

    // reading never copies, also through a non-const vector's const view
    {
        let _scope = ShareCopies::new();
        shared = a.clone();
    }
    let view = &a;
    assert!(view.size() == 3 && view[1] == 2 && view.front() == Some(&9) && view.back() == Some(&3));
    assert!(a.shares_with(&shared));
    let as_vector: &[i32] = a.vec(); // (the conversion to const std::vector& reads)
    assert!(as_vector.len() == 3 && a.shares_with(&shared));

    // erase / insert with an iterator of the shared buffer: the position is the same in the copy
    a.erase(1);
    assert_eq!(a.vec(), &[9, 3][..]);
    assert_eq!(shared.vec(), &[9, 2, 3][..]);
    {
        let _scope = ShareCopies::new();
        shared = a.clone();
    }
    a.insert(1, 5);
    assert_eq!(a.vec(), &[9, 5, 3][..]);
    assert_eq!(shared.vec(), &[9, 3][..]);

    // clear / assign of a shared buffer leave the other side alone
    {
        let _scope = ShareCopies::new();
        shared = a.clone();
    }
    a.clear();
    assert!(a.is_empty() && shared.size() == 3);
    a = CowVector::from_vec(vec![4]);
    assert!(a.size() == 1 && shared.size() == 3);

    // edit() for functions that take a std::vector&
    {
        let _scope = ShareCopies::new();
        shared = a.clone();
    }
    a.edit().push(6);
    assert_eq!(a.vec(), &[4, 6][..]);
    assert_eq!(shared.vec(), &[4][..]);

    // an empty vector holds nothing and shares nothing
    let none: CowVector<i32> = CowVector::new();
    assert!(none.is_empty() && none.data().is_none() && none.identity().is_none() && none.iter().next().is_none());
}
