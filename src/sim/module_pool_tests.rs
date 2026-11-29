//! §2.5.1 invariants for the shared dense module pool.

use crate::sim::module_pool::ModulePool;

#[test]
fn a_reused_slot_needs_a_fresh_handle() {
    let mut pool = ModulePool::default();
    pool.insert(7, "first");
    let stale = pool.handle(7).expect("a live handle");
    pool.remove(7);
    pool.insert(9, "second");
    assert!(pool.get_by_handle(stale).is_none(), "stale handle");

    let fresh = pool.handle(9).expect("the reused slot's handle");
    assert_eq!(fresh.slot(), stale.slot(), "the freed slot was reused");
    assert_ne!(fresh.generation(), stale.generation());
    assert_eq!(pool.get_by_handle(fresh), Some(&"second"));
}

#[test]
fn reinstalling_one_id_keeps_its_slot_and_handle() {
    let mut pool = ModulePool::default();
    pool.insert(3, 10u32);
    let handle = pool.handle(3).expect("a live handle");
    pool.insert(3, 11u32);
    assert_eq!(pool.len(), 1);
    assert_eq!(pool.get(3), Some(&11));
    assert_eq!(pool.handle(3), Some(handle));
}

#[test]
fn clearing_reuses_the_slots_for_later_rows() {
    let mut pool = ModulePool::default();
    for id in 1..=4 {
        pool.insert(id, id as u32);
    }
    let old = pool.handle(2).expect("a live handle");
    pool.clear();
    assert!(pool.is_empty());
    pool.insert(8, 80u32);
    let reused = pool.handle(8).expect("a live handle");
    assert!(reused.slot() < 4, "a cleared slot was reused");
    assert!(pool.get_by_handle(old).is_none());
    assert_eq!(pool.ids().collect::<Vec<_>>(), vec![8]);
}
