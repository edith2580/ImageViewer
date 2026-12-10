//! 개수와 비용(바이트) 상한을 함께 적용하는 스레드 안전 LRU 캐시 (C# `LruCache<TKey, TValue>`).

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::Mutex;

type EvictFn<K, V> = Box<dyn Fn(&K, &V) + Send + Sync>;

struct Entry<V> {
    value: V,
    cost: u64,
    tick: u64,
}

struct Inner<K, V> {
    map: HashMap<K, Entry<V>>,
    /// 사용 순서 (작을수록 오래 전에 쓴 항목).
    order: BTreeMap<u64, K>,
    next_tick: u64,
    total_cost: u64,
}

pub struct LruCache<K, V> {
    max_count: usize,
    max_cost: u64,
    cost_of: Box<dyn Fn(&V) -> u64 + Send + Sync>,
    on_evicted: Option<EvictFn<K, V>>,
    inner: Mutex<Inner<K, V>>,
}

impl<K: Eq + Hash + Clone, V: Clone> LruCache<K, V> {
    pub fn new(
        max_count: usize,
        max_cost: u64,
        cost_of: impl Fn(&V) -> u64 + Send + Sync + 'static,
    ) -> Self {
        Self {
            max_count: max_count.max(1),
            max_cost: max_cost.max(1),
            cost_of: Box::new(cost_of),
            on_evicted: None,
            inner: Mutex::new(Inner {
                map: HashMap::new(),
                order: BTreeMap::new(),
                next_tick: 0,
                total_cost: 0,
            }),
        }
    }

    /// 항목이 밀려나거나 지워질 때 부를 함수 (잠금 밖에서 부른다).
    pub fn with_eviction(mut self, on_evicted: impl Fn(&K, &V) + Send + Sync + 'static) -> Self {
        self.on_evicted = Some(Box::new(on_evicted));
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner<K, V>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn len(&self) -> usize {
        self.lock().map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn total_cost(&self) -> u64 {
        self.lock().total_cost
    }

    pub fn get(&self, key: &K) -> Option<V> {
        let mut inner = self.lock();
        let tick = inner.next_tick;
        let entry = inner.map.get_mut(key)?;
        let old = std::mem::replace(&mut entry.tick, tick);
        let value = entry.value.clone();
        inner.next_tick += 1;
        inner.order.remove(&old);
        inner.order.insert(tick, key.clone());
        Some(value)
    }

    /// 넣는다. 방금 넣은 항목은 남겨 두고, 상한을 넘으면 오래된 항목부터 지운다.
    pub fn insert(&self, key: K, value: V) {
        let mut evicted = Vec::new();
        {
            let mut inner = self.lock();
            if let Some(old) = inner.map.remove(&key) {
                inner.order.remove(&old.tick);
                inner.total_cost -= old.cost;
                evicted.push((key.clone(), old.value));
            }

            let cost = (self.cost_of)(&value);
            let tick = inner.next_tick;
            inner.next_tick += 1;
            inner.map.insert(key.clone(), Entry { value, cost, tick });
            inner.order.insert(tick, key);
            inner.total_cost += cost;

            while inner.map.len() > self.max_count || inner.total_cost > self.max_cost {
                let Some((&oldest, _)) = inner.order.first_key_value() else {
                    break;
                };
                if oldest == tick {
                    break;
                }
                let k = inner.order.remove(&oldest).expect("order entry");
                let e = inner.map.remove(&k).expect("map entry");
                inner.total_cost -= e.cost;
                evicted.push((k, e.value));
            }
        }
        self.notify(evicted);
    }

    /// 조건에 맞는 키의 항목을 지운다.
    pub fn remove_where(&self, mut predicate: impl FnMut(&K) -> bool) {
        let mut removed = Vec::new();
        {
            let mut inner = self.lock();
            let keys: Vec<K> = inner.map.keys().filter(|k| predicate(k)).cloned().collect();
            for k in keys {
                let e = inner.map.remove(&k).expect("map entry");
                inner.order.remove(&e.tick);
                inner.total_cost -= e.cost;
                removed.push((k, e.value));
            }
        }
        self.notify(removed);
    }

    pub fn clear(&self) {
        let removed: Vec<(K, V)> = {
            let mut inner = self.lock();
            inner.order.clear();
            inner.total_cost = 0;
            inner.map.drain().map(|(k, e)| (k, e.value)).collect()
        };
        self.notify(removed);
    }

    fn notify(&self, items: Vec<(K, V)>) {
        if let Some(f) = &self.on_evicted {
            for (k, v) in &items {
                f(k, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn evicts_least_recently_used_by_count() {
        let evicted = Arc::new(Mutex::new(Vec::new()));
        let log = evicted.clone();
        let cache = LruCache::new(2, u64::MAX, |_: &i32| 1)
            .with_eviction(move |k: &&str, _| log.lock().unwrap().push(*k));
        cache.insert("a", 1);
        cache.insert("b", 2);
        assert!(cache.get(&"a").is_some());
        cache.insert("c", 3);

        assert_eq!(*evicted.lock().unwrap(), ["b"]);
        assert!(cache.get(&"b").is_none());
        assert!(cache.get(&"a").is_some());
    }

    #[test]
    fn evicts_by_cost_but_keeps_newest_item() {
        let cache = LruCache::new(100, 10, |v: &u64| *v);
        cache.insert("a", 6);
        cache.insert("b", 6);
        assert_eq!(cache.len(), 1);
        assert!(cache.get(&"b").is_some());

        cache.insert("huge", 50);
        assert_eq!(cache.get(&"huge"), Some(50));
        assert_eq!(cache.total_cost(), 50);
    }

    #[test]
    fn replacing_and_removing_keep_cost_consistent() {
        let cache = LruCache::new(10, 100, |v: &u64| *v);
        cache.insert("a", 10);
        cache.insert("a", 20);
        cache.insert("b", 5);
        assert_eq!(cache.total_cost(), 25);
        cache.remove_where(|k| *k == "a");
        assert_eq!((cache.len(), cache.total_cost()), (1, 5));
        cache.clear();
        assert!(cache.is_empty());
    }
}
