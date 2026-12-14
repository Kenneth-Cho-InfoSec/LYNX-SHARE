//! A vector whose buffer the undo history can share: copies made inside a `ShareCopies` scope share
//! the buffer, and the first change through either side copies it ("copy on write").
//! Port of `src/core/CowVector.h`.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

thread_local! {
    static SHARE_DEPTH: Cell<i32> = const { Cell::new(0) };
    static READ_DEPTH: Cell<i32> = const { Cell::new(0) };
}

// buffers copied because they were shared (for checks)
static SHARED_COPIES: AtomicU64 = AtomicU64::new(0);
static SHARED_COPY_BYTES: AtomicU64 = AtomicU64::new(0);

pub fn shared_copies() -> u64 {
    SHARED_COPIES.load(Ordering::Relaxed)
}
pub fn shared_copy_bytes() -> u64 {
    SHARED_COPY_BYTES.load(Ordering::Relaxed)
}

fn count_shared_copy(bytes: usize) {
    SHARED_COPIES.fetch_add(1, Ordering::Relaxed);
    SHARED_COPY_BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
}

// While one is open on this thread, a read through a non-const view reads the buffer as it is.
#[derive(Default)]
pub struct CowReads;

impl CowReads {
    pub fn new() -> Self {
        READ_DEPTH.with(|d| d.set(d.get() + 1));
        Self
    }
    pub fn active() -> bool {
        READ_DEPTH.with(|d| d.get() > 0)
    }
}

impl Drop for CowReads {
    fn drop(&mut self) {
        READ_DEPTH.with(|d| d.set(d.get() - 1));
    }
}

pub fn cow_read<R, F: FnOnce() -> R>(f: F) -> R {
    let _reads = CowReads::new();
    f()
}

// While one is open on this thread, copies of CowVectors share their buffers.
#[derive(Default)]
pub struct ShareCopies;

impl ShareCopies {
    pub fn new() -> Self {
        SHARE_DEPTH.with(|d| d.set(d.get() + 1));
        Self
    }
    pub fn active() -> bool {
        SHARE_DEPTH.with(|d| d.get() > 0)
    }
}

impl Drop for ShareCopies {
    fn drop(&mut self) {
        SHARE_DEPTH.with(|d| d.set(d.get() - 1));
    }
}

// A std::vector-like container with copy-on-write sharing. `p` null = empty.
#[derive(Debug)]
pub struct CowVector<T> {
    p: Option<Arc<Vec<T>>>,
}

impl<T: Clone> Default for CowVector<T> {
    fn default() -> Self {
        Self { p: None }
    }
}

impl<T: Clone> Clone for CowVector<T> {
    fn clone(&self) -> Self {
        Self { p: copy_of(&self.p) }
    }
}

fn copy_of<T: Clone>(p: &Option<Arc<Vec<T>>>) -> Option<Arc<Vec<T>>> {
    let p = p.as_ref()?;
    if p.is_empty() {
        return None;
    }
    if ShareCopies::active() {
        Some(p.clone())
    } else {
        Some(Arc::new((**p).clone()))
    }
}

impl<T: Clone> CowVector<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_vec(v: Vec<T>) -> Self {
        if v.is_empty() {
            Self::default()
        } else {
            Self { p: Some(Arc::new(v)) }
        }
    }

    pub fn from_slice(v: &[T]) -> Self {
        Self::from_vec(v.to_vec())
    }

    // ---- reading (never copies) ----
    pub fn vec(&self) -> &[T] {
        self.p.as_deref().map(|v| v.as_slice()).unwrap_or(&[])
    }
    pub fn as_slice(&self) -> &[T] {
        self.vec()
    }
    pub fn size(&self) -> usize {
        self.p.as_ref().map(|p| p.len()).unwrap_or(0)
    }
    pub fn len(&self) -> usize {
        self.size()
    }
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, T> {
        self.edit().iter_mut()
    }
    pub fn is_empty(&self) -> bool {
        self.p.as_ref().map(|p| p.is_empty()).unwrap_or(true)
    }
    pub fn capacity(&self) -> usize {
        self.p.as_ref().map(|p| p.capacity()).unwrap_or(0)
    }
    pub fn get(&self, i: usize) -> Option<&T> {
        self.p.as_ref().and_then(|p| p.get(i))
    }
    pub fn front(&self) -> Option<&T> {
        self.p.as_ref().and_then(|p| p.first())
    }
    pub fn back(&self) -> Option<&T> {
        self.p.as_ref().and_then(|p| p.last())
    }
    pub fn data(&self) -> Option<&T> {
        self.p.as_ref().and_then(|p| p.first())
    }
    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.as_slice().iter()
    }

    // the buffer is the same object as `o`'s (shared by a history copy, not changed since)
    pub fn shares_with(&self, o: &Self) -> bool {
        match (&self.p, &o.p) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    pub fn is_shared(&self) -> bool {
        self.p.as_ref().map(|p| Arc::strong_count(p) > 1).unwrap_or(false)
    }
    pub fn identity(&self) -> Option<*const Vec<T>> {
        self.p.as_ref().map(|p| Arc::as_ptr(p))
    }

    // ---- writing (the buffer is made this vector's own first) ----
    pub fn edit(&mut self) -> &mut Vec<T> {
        if self.p.as_ref().map(|p| Arc::strong_count(p) == 1).unwrap_or(false) {
            return Arc::get_mut(self.p.as_mut().unwrap()).unwrap();
        }
        self.make_own()
    }

    fn access(&mut self) -> &mut Vec<T> {
        if self.p.is_some() && (self.is_shared() || CowReads::active()) {
            return Arc::get_mut(self.p.as_mut().unwrap()).unwrap();
        }
        self.make_own()
    }

    fn make_own(&mut self) -> &mut Vec<T> {
        if self.p.is_none() {
            self.p = Some(Arc::new(Vec::new()));
        } else if self.is_shared() {
            // the elements' own shared containers stay shared with the history's copy: only this level is
            // copied, each inner one when it is next changed
            let _inner = ShareCopies::new();
            let p = self.p.as_ref().unwrap();
            let cloned = (**p).clone();
            count_shared_copy(cloned.len() * std::mem::size_of::<T>());
            self.p = Some(Arc::new(cloned));
        }
        Arc::get_mut(self.p.as_mut().unwrap()).unwrap()
    }

    pub fn clear(&mut self) {
        if self.p.as_ref().map(|p| Arc::strong_count(p) == 1).unwrap_or(false) {
            Arc::get_mut(self.p.as_mut().unwrap()).unwrap().clear();
        } else {
            self.p = None;
        }
    }
    pub fn reserve(&mut self, n: usize) {
        self.edit().reserve(n);
    }
    pub fn shrink_to_fit(&mut self) {
        if self.p.as_ref().map(|p| Arc::strong_count(p) == 1).unwrap_or(false) {
            Arc::get_mut(self.p.as_mut().unwrap()).unwrap().shrink_to_fit();
        }
    }
    pub fn resize(&mut self, n: usize, value: T)
    where
        T: Clone,
    {
        if n != self.size() {
            self.edit().resize(n, value);
        }
    }
    pub fn push(&mut self, value: T) {
        self.edit().push(value);
    }
    pub fn pop(&mut self) -> Option<T> {
        self.edit().pop()
    }
    pub fn extend<I: IntoIterator<Item = T>>(&mut self, items: I) {
        self.edit().extend(items);
    }
    pub fn assign(&mut self, v: Vec<T>) {
        *self = CowVector::from_vec(v);
    }
    pub fn swap(&mut self, o: &mut Self) {
        std::mem::swap(&mut self.p, &mut o.p);
    }
    pub fn insert(&mut self, at: usize, value: T) {
        self.edit().insert(at, value);
    }
    pub fn remove(&mut self, at: usize) -> T {
        self.edit().remove(at)
    }
    pub fn erase(&mut self, at: usize) {
        self.edit().remove(at);
    }
    pub fn erase_range(&mut self, first: usize, last: usize) {
        self.edit().drain(first..last);
    }
}

impl<T: Clone> std::ops::Index<usize> for CowVector<T> {
    type Output = T;
    fn index(&self, i: usize) -> &T {
        &self.vec()[i]
    }
}

impl<T: Clone> std::ops::IndexMut<usize> for CowVector<T> {
    fn index_mut(&mut self, i: usize) -> &mut T {
        &mut self.access()[i]
    }
}

impl<T: Clone + PartialEq> PartialEq for CowVector<T> {
    fn eq(&self, o: &Self) -> bool {
        match (&self.p, &o.p) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            (None, None) => true,
            _ => self.vec() == o.vec(),
        }
    }
}

impl<T: Clone + PartialEq> PartialEq<Vec<T>> for CowVector<T> {
    fn eq(&self, o: &Vec<T>) -> bool {
        self.vec() == o.as_slice()
    }
}

impl<T: Clone> From<Vec<T>> for CowVector<T> {
    fn from(v: Vec<T>) -> Self {
        Self::from_vec(v)
    }
}

// A string the undo history can share in the same way.
#[derive(Debug, Default)]
pub struct CowString {
    p: Option<Arc<String>>,
}

impl Clone for CowString {
    fn clone(&self) -> Self {
        match &self.p {
            None => Self::default(),
            Some(p) => {
                if p.is_empty() {
                    Self::default()
                } else if ShareCopies::active() {
                    Self { p: Some(p.clone()) }
                } else {
                    Self { p: Some(Arc::new((**p).clone())) }
                }
            }
        }
    }
}

impl CowString {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn str(&self) -> &str {
        self.p.as_deref().map(|s| s.as_str()).unwrap_or("")
    }
    pub fn size(&self) -> usize {
        self.p.as_ref().map(|p| p.len()).unwrap_or(0)
    }
    pub fn is_empty(&self) -> bool {
        self.p.as_ref().map(|p| p.is_empty()).unwrap_or(true)
    }
    pub fn shares_with(&self, o: &Self) -> bool {
        match (&self.p, &o.p) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    pub fn identity(&self) -> Option<*const String> {
        self.p.as_ref().map(|p| Arc::as_ptr(p))
    }

    pub fn edit(&mut self) -> &mut String {
        if self.p.is_none() {
            self.p = Some(Arc::new(String::new()));
        } else if self.p.as_ref().map(|p| Arc::strong_count(p) > 1).unwrap_or(false) {
            let cloned = (*self.p.as_ref().unwrap()).as_str().to_string();
            count_shared_copy(cloned.len());
            self.p = Some(Arc::new(cloned));
        }
        Arc::get_mut(self.p.as_mut().unwrap()).unwrap()
    }

    pub fn clear(&mut self) {
        if self.p.as_ref().map(|p| Arc::strong_count(p) == 1).unwrap_or(false) {
            Arc::get_mut(self.p.as_mut().unwrap()).unwrap().clear();
        } else {
            self.p = None;
        }
    }

    pub fn assign(&mut self, s: &str) {
        self.edit().clear();
        self.edit().push_str(s);
    }

    pub fn swap(&mut self, o: &mut Self) {
        std::mem::swap(&mut self.p, &mut o.p);
    }
}

impl From<String> for CowString {
    fn from(s: String) -> Self {
        if s.is_empty() {
            Self::default()
        } else {
            Self { p: Some(Arc::new(s)) }
        }
    }
}

impl From<&str> for CowString {
    fn from(s: &str) -> Self {
        Self::from(s.to_string())
    }
}

impl PartialEq for CowString {
    fn eq(&self, o: &Self) -> bool {
        match (&self.p, &o.p) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            _ => self.str() == o.str(),
        }
    }
}

impl PartialEq<str> for CowString {
    fn eq(&self, o: &str) -> bool {
        self.str() == o
    }
}

impl PartialEq<&str> for CowString {
    fn eq(&self, o: &&str) -> bool {
        self.str() == *o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    // the shared-copy counters are process-wide: serialize the tests that assert on them
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn serial() -> MutexGuard<'static, ()> {
        TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn a_copy_outside_a_share_scope_is_deep() {
        let _serial = serial();
        let a: CowVector<i32> = vec![1, 2, 3].into();
        let mut b = a.clone();
        assert!(!a.shares_with(&b));
        b.push(4);
        assert_eq!(a.as_slice(), &[1, 2, 3]);
        assert_eq!(b.as_slice(), &[1, 2, 3, 4]);
    }

    #[test]
    fn a_history_copy_shares_and_the_first_change_copies() {
        let _serial = serial();
        let mut song: CowVector<i32> = vec![1, 2, 3].into();
        let history;
        {
            let _share = ShareCopies::new();
            history = song.clone();
        }
        assert!(song.shares_with(&history));
        let before = shared_copies();
        song.push(4);
        assert_eq!(shared_copies(), before + 1);
        assert!(!song.shares_with(&history));
        assert_eq!(history.as_slice(), &[1, 2, 3]);
        assert_eq!(song.as_slice(), &[1, 2, 3, 4]);
    }

    #[test]
    fn clearing_a_shared_vector_leaves_the_history_alone() {
        let _serial = serial();
        let mut song: CowVector<i32> = vec![1, 2, 3].into();
        let history = {
            let _share = ShareCopies::new();
            song.clone()
        };
        song.clear();
        assert!(song.is_empty());
        assert_eq!(history.as_slice(), &[1, 2, 3]);
    }

    #[test]
    fn nested_containers_stay_shared_when_the_outer_one_is_copied() {
        let _serial = serial();
        let inner: CowVector<i32> = vec![1, 2].into();
        let mut outer: CowVector<CowVector<i32>> = vec![inner.clone()].into();
        let history = {
            let _share = ShareCopies::new();
            outer.clone()
        };
        // the outer buffer is copied on the first change; its element is copied inside a ShareCopies
        // scope, so the inner buffer stays shared
        outer.push(CowVector::from_vec(vec![3]));
        assert!(outer.as_slice()[0].shares_with(&history.as_slice()[0]));
    }

    #[test]
    fn cow_reads_lets_a_non_const_view_read_without_copying() {
        let _serial = serial();
        let data: CowVector<i32> = vec![1, 2, 3].into();
        let history = {
            let _share = ShareCopies::new();
            data.clone()
        };
        assert!(data.shares_with(&history));
        let before = shared_copies();
        let sum = cow_read(|| data.iter().sum::<i32>());
        assert_eq!(sum, 6);
        assert_eq!(shared_copies(), before);
    }

    #[test]
    fn cow_string_shares_like_cow_vector() {
        let _serial = serial();
        let mut a: CowString = "hello".into();
        let history = {
            let _share = ShareCopies::new();
            a.clone()
        };
        assert!(a.shares_with(&history));
        a.edit().push_str(" world");
        assert_eq!(history.str(), "hello");
        assert_eq!(a.str(), "hello world");
        assert!(!a.shares_with(&history));
        a.clear();
        assert!(a.is_empty());
        assert_eq!(history.str(), "hello");
        assert_eq!(CowString::default().str(), "");
    }
}
