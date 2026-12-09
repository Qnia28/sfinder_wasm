use pc_core::Piece;
use pc_core::queue_trie::{QueueTrie, QueueTrieScratch};
use std::rc::Rc;

pub(crate) const MAX_QUEUE_LEN: usize = 21;
// `queue_buildable` packs `(queue_len + 1) * 8` states into `[u64; 3]` (192 bits).
const _: () = assert!((MAX_QUEUE_LEN + 1) * 8 <= 3 * 64);

#[derive(Default)]
pub(crate) struct PreparedQueueCache {
    queues: Vec<(u64, u8)>,
    cache: Option<QueuePrefixCache>,
}

impl PreparedQueueCache {
    pub(crate) fn take(
        &mut self,
        queues: &[(u64, u8)],
        use_hold: bool,
    ) -> Option<QueuePrefixCache> {
        self.cache
            .take()
            .filter(|cache| cache.use_hold == use_hold && self.queues.as_slice() == queues)
    }

    pub(crate) fn store(&mut self, queues: &[(u64, u8)], cache: QueuePrefixCache) {
        queues.clone_into(&mut self.queues);
        self.cache = Some(cache);
    }

    pub(crate) fn clear(&mut self) {
        self.cache = None;
        self.queues.clear();
    }
}

pub(crate) struct QueuePrefixCache {
    pub(crate) frontiers: Vec<Rc<[u32]>>,
    frontier_index: pc_core::FastMap<Rc<[u32]>, u32>,
    frontier_steps: pc_core::FastMap<(u32, u8), u32>,
    frontier_bytes: usize,
    cache_bytes: usize,
    existence: pc_core::FastMap<u64, bool>,
    pub(crate) trie: QueueTrie,
    scratch: QueueTrieScratch,
    use_hold: bool,
    cache: pc_core::FastMap<u64, Rc<[u64]>>,
    #[cfg(feature = "research")]
    queues: Vec<(u64, u8)>,
    #[cfg(feature = "research")]
    pub(crate) order_engine: u8,
    pub(crate) order_budget: usize,
    #[cfg(feature = "research")]
    pub(crate) order_fallback: bool,
}
impl QueuePrefixCache {
    pub(crate) fn new(queues: &[(u64, u8)], use_hold: bool) -> Self {
        let bits: Vec<_> = queues.iter().map(|q| q.0).collect();
        let lens: Vec<_> = queues.iter().map(|q| q.1).collect();
        let trie = QueueTrie::new(&bits, &lens).expect("validated batch queues");
        let scratch = QueueTrieScratch::new(trie.node_count());
        let initial: Rc<[u32]> = trie.initial_frontier().into();
        let mut frontier_index = pc_core::FastMap::default();
        frontier_index.insert(Rc::clone(&initial), 0);
        Self {
            frontiers: vec![initial],
            frontier_index,
            frontier_steps: pc_core::FastMap::default(),
            frontier_bytes: 80,
            cache_bytes: 0,
            existence: pc_core::FastMap::default(),
            trie,
            scratch,
            use_hold,
            cache: pc_core::FastMap::default(),
            #[cfg(feature = "research")]
            queues: queues.to_vec(),
            #[cfg(feature = "research")]
            order_engine: 0,
            order_budget: 200_000,
            #[cfg(feature = "research")]
            order_fallback: false,
        }
    }
    pub(crate) fn advance(&mut self, frontier: u32, piece: Piece, budget: usize) -> Option<u32> {
        if budget == 0 {
            return None;
        }
        let key = (frontier, piece as u8);
        if let Some(&hit) = self.frontier_steps.get(&key) {
            return Some(hit);
        }
        let next: Rc<[u32]> = self
            .trie
            .advance_frontier(
                &self.frontiers[frontier as usize],
                piece,
                self.use_hold,
                &mut self.scratch,
            )
            .into();
        let id = if next.is_empty() {
            u32::MAX
        } else if let Some(&id) = self.frontier_index.get(&next) {
            id
        } else {
            let bytes = next.len() * 4 + 80;
            if self.frontiers.len() >= budget || self.frontier_bytes + bytes > 16 * 1024 * 1024 {
                return None;
            }
            let id = self.frontiers.len() as u32;
            self.frontier_index.insert(Rc::clone(&next), id);
            self.frontiers.push(next);
            crate::diagnostics::add(10, 1);
            self.frontier_bytes += bytes;
            id
        };
        if self.frontier_steps.len() < 200_000 {
            self.frontier_steps.insert(key, id);
        }
        Some(id)
    }
    pub(crate) fn any(&mut self, order: u64, len: u8) -> bool {
        #[cfg(feature = "research")]
        if self.order_engine == 1 {
            return self
                .queues
                .iter()
                .any(|&(queue, qlen)| queue_buildable(queue, qlen, order, len, self.use_hold));
        }
        let key = order | ((len as u64) << 48);
        if let Some(&result) = self.existence.get(&key) {
            return result;
        }
        let mut encoded = 0u64;
        for i in 0..len {
            encoded |= (((order >> (i as u32 * 3)) & 7) + 1) << (i as u32 * 3);
        }
        let result = self
            .trie
            .accepts_order(encoded, len, self.use_hold, &mut self.scratch);
        // Retention only: exceeding the budget keeps exact uncached evaluation.
        if self.existence.len() < 200_000 {
            self.existence.insert(key, result);
        }
        result
    }
    pub(crate) fn viable(&mut self, order: u64, len: u8) -> Rc<[u64]> {
        let key = order | ((len as u64) << 48);
        if let Some(bits) = self.cache.get(&key) {
            return Rc::clone(bits);
        }
        // Cover stores zero-based piece codes; the common order API uses 1..7.
        let mut encoded = 0u64;
        for i in 0..len {
            encoded |= (((order >> (i as u32 * 3)) & 7) + 1) << (i as u32 * 3);
        }
        let bits: Rc<[u64]> = self
            .trie
            .coverage_for_order(encoded, len, self.use_hold, &mut self.scratch)
            .into();
        let bytes = bits.len() * 8 + 48;
        if self.cache_bytes + bytes <= 16 * 1024 * 1024 {
            self.cache_bytes += bytes;
            self.cache.insert(key, Rc::clone(&bits));
        }
        bits
    }
}

#[inline]
pub(crate) fn piece_at(packed: u64, index: usize) -> u8 {
    ((packed >> (index * 3)) & 7) as u8
}

#[inline]
#[cfg(any(test, feature = "research"))]
pub(crate) fn order_piece(order: u64, index: usize) -> u8 {
    ((order >> (index * 3)) & 7) as u8
}

// Each bit is a (queue index, held piece) state.
// A held piece of 7 represents an empty hold slot.
// Reference scan for the research order engine and Rust tests.
#[cfg(any(test, feature = "research"))]
pub(crate) fn queue_buildable(
    queue: u64,
    queue_len: u8,
    order: u64,
    order_len: u8,
    use_hold: bool,
) -> bool {
    let n = queue_len as usize;
    if n > MAX_QUEUE_LEN {
        return false;
    }
    let state_count = (n + 1) * 8;
    let words = state_count.div_ceil(64);
    let mut cur = [0u64; 3];
    let mut next = [0u64; 3];
    cur[0] = 1u64 << 7; // idx=0, empty hold

    for oi in 0..order_len as usize {
        let wanted = order_piece(order, oi);
        next[..words].fill(0);
        let mut any = false;
        for (wi, &word) in cur.iter().take(words).enumerate() {
            let mut states = word;
            while states != 0 {
                let bit = states.trailing_zeros() as usize;
                states &= states - 1;
                let state = wi * 64 + bit;
                if state >= state_count {
                    continue;
                }
                let idx = state >> 3;
                let hold = state & 7;
                let mut add = |ni: usize, nh: usize| {
                    let id = (ni << 3) | nh;
                    next[id >> 6] |= 1u64 << (id & 63);
                    any = true;
                };
                if idx < n && piece_at(queue, idx) == wanted {
                    add(idx + 1, hold);
                }
                if use_hold {
                    if hold == 7 {
                        if idx + 1 < n && piece_at(queue, idx + 1) == wanted {
                            add(idx + 2, piece_at(queue, idx) as usize);
                        }
                    } else if hold as u8 == wanted {
                        if idx < n {
                            add(idx + 1, piece_at(queue, idx) as usize);
                        } else if idx == n {
                            add(idx, 7);
                        }
                    }
                }
            }
        }
        if !any {
            return false;
        }
        std::mem::swap(&mut cur, &mut next);
    }
    true
}
