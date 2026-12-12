//! 작업 대기열 (C# `PriorityGate` · `SharedWork`). C# 의 async 대신 스레드를 막고 기다리며,
//! 취소는 [`CancelToken`] 을 짧은 간격으로 확인한다.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use iv_core::CancelToken;

use crate::{DecodeError, Result};

const POLL: Duration = Duration::from_millis(20);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct GateState {
    next_id: u64,
    running: Vec<(u64, CancelToken)>,
}

/// 화면에 바로 보일 작업(전경)의 동시 실행 수를 제한하는 대기열.
/// 이미 시작된 디코딩 · 축소는 중간에 멈출 수 없어서, 빠르게 넘기면 "이미 지나간 이미지"의 작업이
/// 자리를 차지해 지금 보려는 이미지가 그 뒤에서 기다리게 된다.
/// 실행 중인 작업 중 아직 필요한(요청이 취소되지 않은) 작업이 `capacity` 보다 적으면,
/// 지나간 작업이 끝나기를 기다리지 않고 `burst_capacity` 까지 바로 시작한다.
/// (`capacity == burst_capacity` 이면 보통 세마포어와 같다)
pub struct PriorityGate {
    capacity: usize,
    burst_capacity: usize,
    state: Mutex<GateState>,
    changed: Condvar,
}

/// 자리. 놓으면(drop) 돌려준다.
pub struct GateSlot<'a> {
    gate: &'a PriorityGate,
    id: u64,
}

impl Drop for GateSlot<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.gate.state);
        state.running.retain(|(id, _)| *id != self.id);
        drop(state);
        self.gate.changed.notify_all();
    }
}

impl PriorityGate {
    pub fn new(capacity: usize, burst_capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            burst_capacity: burst_capacity.max(capacity),
            state: Mutex::new(GateState {
                next_id: 0,
                running: Vec::new(),
            }),
            changed: Condvar::new(),
        }
    }

    /// 현재 실행 중인 작업 수 (테스트용).
    pub fn running_count(&self) -> usize {
        lock(&self.state).running.len()
    }

    /// 자리를 얻을 때까지 기다린다. `owner` 가 취소되면 이 작업은 "지나간 작업"으로 취급되어
    /// 다른 요청이 그 자리를 넘어설 수 있다. 기다리는 중에 취소되면 `Cancelled`.
    pub fn enter(&self, owner: &CancelToken) -> Result<GateSlot<'_>> {
        let mut state = lock(&self.state);
        loop {
            if owner.is_cancelled() {
                return Err(DecodeError::Cancelled);
            }
            let needed = state
                .running
                .iter()
                .filter(|(_, o)| !o.is_cancelled())
                .count();
            let count = state.running.len();
            if count < self.capacity || (needed < self.capacity && count < self.burst_capacity) {
                let id = state.next_id;
                state.next_id += 1;
                state.running.push((id, owner.clone()));
                return Ok(GateSlot { gate: self, id });
            }
            // 자리가 비거나, 실행 중인 작업의 요청이 취소되어 넘어설 수 있게 될 때까지 짧게 기다린다.
            state = self
                .changed
                .wait_timeout(state, POLL)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

struct Slot<V> {
    result: Mutex<Option<Result<V>>>,
    done: Condvar,
}

/// 같은 키의 작업이 진행 중이면 새로 시작하지 않고 그 작업을 함께 기다리게 한다.
/// 예: 미리 읽기가 디코딩 중인 이미지로 사용자가 이동하면, 처음부터 다시 디코딩하지 않고 그 결과를 이어받는다.
/// 작업은 별도 스레드에서 실행되어, 시작한 요청자가 취소해도 끝까지 수행된다 (함께 기다리는 요청이 쓸 수 있도록).
pub struct SharedWork<K, V> {
    running: Arc<Mutex<HashMap<K, Arc<Slot<V>>>>>,
}

impl<K, V> Default for SharedWork<K, V> {
    fn default() -> Self {
        Self {
            running: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl<K, V> SharedWork<K, V>
where
    K: Eq + Hash + Clone + Send + 'static,
    V: Clone + Send + 'static,
{
    pub fn new() -> Self {
        Self::default()
    }

    /// 진행 중인 작업 수 (테스트용).
    pub fn running_count(&self) -> usize {
        lock(&self.running).len()
    }

    fn get_or_start(
        &self,
        key: &K,
        start: impl FnOnce() -> Result<V> + Send + 'static,
    ) -> Arc<Slot<V>> {
        let mut running = lock(&self.running);
        if let Some(slot) = running.get(key) {
            return slot.clone();
        }
        let slot = Arc::new(Slot {
            result: Mutex::new(None),
            done: Condvar::new(),
        });
        running.insert(key.clone(), slot.clone());
        drop(running);

        let map = self.running.clone();
        let key = key.clone();
        let worker = slot.clone();
        std::thread::Builder::new()
            .name("iv-shared-work".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(start))
                    .unwrap_or_else(|_| Err(DecodeError::failed(crate::msg_undecodable())));
                {
                    let mut running = lock(&map);
                    if running.get(&key).is_some_and(|s| Arc::ptr_eq(s, &worker)) {
                        running.remove(&key);
                    }
                }
                *lock(&worker.result) = Some(result);
                worker.done.notify_all();
            })
            .expect("thread spawn");
        slot
    }

    /// 공유 작업을 기다린다. `start` 는 같은 키의 작업이 없을 때만 별도 스레드에서 실행된다.
    /// 함께 기다리던 작업이 (다른 요청자의 취소로) 시작 전에 취소되었으면 이 요청자의 조건으로 다시 시작한다.
    /// `start` 는 다시 시작할 때마다 새로 만든다.
    pub fn run<F>(&self, key: K, cancel: &CancelToken, mut start: impl FnMut() -> F) -> Result<V>
    where
        F: FnOnce() -> Result<V> + Send + 'static,
    {
        let mut attempt = 0;
        loop {
            let slot = self.get_or_start(&key, start());
            let result = {
                let mut guard = lock(&slot.result);
                loop {
                    if let Some(result) = guard.as_ref() {
                        break result.clone();
                    }
                    if cancel.is_cancelled() {
                        return Err(DecodeError::Cancelled);
                    }
                    guard = slot
                        .done
                        .wait_timeout(guard, POLL)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
            };
            match result {
                Err(DecodeError::Cancelled) if !cancel.is_cancelled() && attempt < 3 => {
                    attempt += 1
                }
                other => return other,
            }
        }
    }
}
