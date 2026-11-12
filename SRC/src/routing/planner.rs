//! The planners: the via index (free casters and trunks with room, by
//! frame position) and the searches over it: direct, via one or two
//! intermediate frames, and what a seeker is allowed to use.

use super::*;

/// FNV-1a: the via index hashes frame ids and position pairs thousands
/// of times per search, where the default SipHash costs more than the search.
#[derive(Default, Clone, Copy)]
struct Fnv(u64);
impl std::hash::Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 { 0xcbf2_9ce4_8422_2325 } else { self.0 };
        for b in bytes {
            h = (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        self.0 = h;
    }
}
type FastHash = std::hash::BuildHasherDefault<Fnv>;

/// What the via search asks of the fleet, by frame position: free casters
/// per frame and which frame pairs have a trunk with a free channel, so
/// the n² candidate paths are checked without rescanning every frame and
/// trunk (that rescan made a two-hop search take seconds on a full fleet).
/// Kept on the `State`: the frame part is built once, the trunk part is
/// recomputed in place after the trunks change (`trunks_changed`).
#[derive(Debug, Clone, Default)]
pub(super) struct ViaIndex {
    pos: HashMap<String, u32, FastHash>,
    /// Frame id and casters at each position.
    ids: Vec<String>,
    casters: Vec<usize>,
    free: Vec<usize>,
    room: HashSet<(u32, u32), FastHash>,
    /// Frames each frame reaches over a trunk with room.
    adj: Vec<Vec<u32>>,
}

impl ViaIndex {
    fn build(st: &State) -> ViaIndex {
        let mut ix = ViaIndex { pos: HashMap::with_capacity_and_hasher(st.frames.len(), FastHash::default()), ..ViaIndex::default() };
        for f in &st.frames {
            if !ix.pos.contains_key(&f.id) {
                ix.pos.insert(f.id.clone(), ix.ids.len() as u32);
                ix.ids.push(f.id.clone());
                ix.casters.push(f.casters);
            }
        }
        ix.refresh_trunks(st);
        ix
    }
    /// Still the same frames, in the same order?
    fn same_frames(&self, st: &State) -> bool {
        self.ids.len() == st.frames.len() && st.frames.iter().zip(&self.ids).zip(&self.casters).all(|((f, id), c)| f.id == *id && f.casters == *c)
    }
    fn refresh_trunks(&mut self, st: &State) {
        self.free.clone_from(&self.casters);
        self.room.clear();
        self.adj.resize_with(self.ids.len(), Vec::new);
        self.adj.iter_mut().for_each(Vec::clear);
        for t in &st.trunks {
            let (Some(&a), Some(&b)) = (self.pos.get(&t.a_frame), self.pos.get(&t.b_frame)) else { continue };
            self.free[a as usize] = self.free[a as usize].saturating_sub(1);
            if a != b {
                self.free[b as usize] = self.free[b as usize].saturating_sub(1);
            }
            if t.free() > 0 && self.room.insert((a.min(b), a.max(b))) {
                self.adj[a as usize].push(b);
                self.adj[b as usize].push(a);
            }
        }
    }
    fn at(&self, f: &str) -> Option<u32> {
        self.pos.get(f).copied()
    }
    fn id(&self, f: u32) -> &str {
        &self.ids[f as usize]
    }
    fn free(&self, f: u32) -> usize {
        self.free[f as usize]
    }
    fn has_room(&self, x: u32, y: u32) -> bool {
        self.room.contains(&(x.min(y), x.max(y)))
    }
    /// Could a single hop x-y be made, on its own?
    fn hop(&self, x: u32, y: u32) -> bool {
        self.has_room(x, y) || (self.free(x) > 0 && self.free(y) > 0)
    }
    /// `State::evaluate` without building the plan: the new trunks the
    /// path needs, or None when it is not feasible.
    fn cost(&self, path: &[u32]) -> Option<usize> {
        let mut taken: [(u32, usize); 8] = [(u32::MAX, 0); 8];
        let mut used = 0;
        let mut new = 0;
        let held = |f: u32, taken: &[(u32, usize)]| taken.iter().find(|t| t.0 == f).map_or(0, |t| t.1);
        for w in path.windows(2) {
            let (x, y) = (w[0], w[1]);
            if self.has_room(x, y) {
                continue;
            }
            if self.free(x).saturating_sub(held(x, &taken[..used])) == 0 || self.free(y).saturating_sub(held(y, &taken[..used])) == 0 {
                return None;
            }
            for f in [x, y] {
                match taken[..used].iter_mut().find(|t| t.0 == f) {
                    Some(t) => t.1 += 1,
                    None => {
                        taken[used] = (f, 1);
                        used += 1;
                    }
                }
            }
            new += 1;
        }
        Some(new)
    }
}

impl State {
    pub(super) fn plan_direct(&self, from: &str, to: &str) -> Option<Plan> {
        if let Some(t) = self.existing_with_room(from, to) {
            return Some(Plan { steps: vec![(from.into(), to.into(), Some(t.id.clone()))] });
        }
        if self.free_casters(from) > 0 && self.free_casters(to) > 0 {
            return Some(Plan { steps: vec![(from.into(), to.into(), None)] });
        }
        None
    }

    /// Evaluate one candidate path. Existing trunks with room are preferred
    /// over binding new casters; caster consumption along the path is
    /// tracked so a frame is never over-committed within one plan.
    pub(super) fn evaluate(&self, path: &[&str]) -> Option<Plan> {
        let mut tentative: HashMap<&str, usize> = HashMap::new();
        let mut steps = Vec::with_capacity(path.len().saturating_sub(1));
        for w in path.windows(2) {
            let (x, y) = (w[0], w[1]);
            if let Some(t) = self.existing_with_room(x, y) {
                steps.push((x.to_string(), y.to_string(), Some(t.id.clone())));
                continue;
            }
            let fx = self.free_casters(x).saturating_sub(*tentative.get(x).unwrap_or(&0));
            let fy = self.free_casters(y).saturating_sub(*tentative.get(y).unwrap_or(&0));
            if fx == 0 || fy == 0 {
                return None;
            }
            *tentative.entry(x).or_default() += 1;
            *tentative.entry(y).or_default() += 1;
            steps.push((x.to_string(), y.to_string(), None));
        }
        Some(Plan { steps })
    }

    #[cfg(test)]
    pub(super) fn candidates<'a>(&'a self, from: &str, to: &str) -> Vec<&'a str> {
        self.frames
            .iter()
            .map(|f| f.id.as_str())
            .filter(|f| *f != from && *f != to)
            .collect()
    }

    /// The via index, brought up to date with the trunks.
    pub(super) fn via_index(&self) -> std::cell::Ref<'_, ViaIndex> {
        {
            let mut c = self.via_cache.borrow_mut();
            match c.as_mut() {
                Some(ix) if ix.same_frames(self) => {
                    if self.via_stale.get() {
                        ix.refresh_trunks(self);
                    }
                }
                _ => *c = Some(ViaIndex::build(self)),
            }
            self.via_stale.set(false);
        }
        std::cell::Ref::map(self.via_cache.borrow(), |c| c.as_ref().expect("built above"))
    }

    /// Every change to the trunks or their channels goes through here, so
    /// the via index is never stale.
    pub(super) fn trunks_changed(&mut self) {
        self.via_stale.set(true);
    }

    /// All feasible plans with exactly `intermediates` frames between
    /// `from` and `to`, best first (fewest new trunks). Same answer as
    /// running `evaluate` on every path in order, found from the index.
    pub(super) fn via_plans(&self, from: &str, to: &str, intermediates: usize, limit: usize) -> Vec<Plan> {
        if limit == 0 {
            return Vec::new();
        }
        let ix = self.via_index();
        let (Some(f), Some(t)) = (ix.at(from), ix.at(to)) else { return Vec::new() };
        // Candidates in frame order, as positions.
        let cands: Vec<u32> = (0..ix.free.len() as u32).filter(|&m| m != f && m != t).collect();
        if intermediates == 2 && limit == 1 {
            return Self::best_two_hop(&ix, &cands, f, t)
                .and_then(|(m1, m2)| self.evaluate(&[from, ix.id(m1), ix.id(m2), to]))
                .into_iter()
                .collect();
        }
        // (new trunks, first intermediate, second intermediate) in search order.
        let mut found: Vec<(usize, u32, Option<u32>)> = Vec::new();
        let mut zeros = 0;
        let mut keep = |cost: usize, m1, m2| {
            found.push((cost, m1, m2));
            zeros += (cost == 0) as usize;
            // Nothing later can beat `limit` plans that need no new trunk.
            zeros >= limit
        };
        match intermediates {
            1 => {
                for &m in &cands {
                    if let Some(c) = ix.cost(&[f, m, t])
                        && keep(c, m, None) {
                            break;
                        }
                }
            }
            2 => {
                // A path is only feasible if its first and last hops are.
                let firsts: Vec<u32> = cands.iter().copied().filter(|&m| ix.hop(f, m)).collect();
                let lasts: Vec<u32> = cands.iter().copied().filter(|&m| ix.hop(m, t)).collect();
                'outer: for &m1 in &firsts {
                    for &m2 in &lasts {
                        if m1 != m2
                            && let Some(c) = ix.cost(&[f, m1, m2, t])
                                && keep(c, m1, Some(m2)) {
                                    break 'outer;
                                }
                    }
                }
            }
            _ => {}
        }
        found.sort_by_key(|x| x.0);
        found.truncate(limit);
        found
            .into_iter()
            .filter_map(|(_, m1, m2)| match m2 {
                Some(m2) => self.evaluate(&[from, ix.id(m1), ix.id(m2), to]),
                None => self.evaluate(&[from, ix.id(m1), to]),
            })
            .collect()
    }

    /// The first of the cheapest paths f-m1-m2-t, in search order, without
    /// trying every pair. A hop rides an existing trunk with room when there
    /// is one (cost 0), else needs a free caster at both ends (cost 1, and
    /// m1 or m2 then needs two when both its hops are new). So for each m1
    /// the best m2 is among m1's trunk neighbours, or the first frame (in
    /// order) that reaches `t` cheaply and is not one.
    pub(super) fn best_two_hop(ix: &ViaIndex, cands: &[u32], f: u32, t: u32) -> Option<(u32, u32)> {
        let h1 = |m: u32| if ix.has_room(f, m) { Some(0) } else if ix.free(f) >= 1 && ix.free(m) >= 1 { Some(1) } else { None };
        // m2 candidates for a new middle hop, by what their last hop costs.
        let last0: Vec<u32> = cands.iter().copied().filter(|&m| ix.has_room(m, t) && ix.free(m) >= 1).collect();
        let last1: Vec<u32> = cands.iter().copied().filter(|&m| !ix.has_room(m, t) && ix.free(m) >= 2 && ix.free(t) >= 1).collect();
        // Positions follow frame order, so they compare as search order.
        let mut best: Option<(usize, u32, u32)> = None;
        for &m1 in cands {
            let Some(c1) = h1(m1) else { continue };
            if best.is_some_and(|b| b.0 <= c1) {
                continue;
            }
            let mut inner: Option<(usize, u32)> = None; // (cost of hops 2+3, m2)
            let offer = |c: usize, m2: u32, inner: &mut Option<(usize, u32)>| {
                if inner.is_none_or(|b| (c, m2) < b) {
                    *inner = Some((c, m2));
                }
            };
            // Middle hop over an existing trunk.
            for &m2 in &ix.adj[m1 as usize] {
                if m2 == f || m2 == t || m2 == m1 {
                    continue;
                }
                if ix.has_room(m2, t) {
                    offer(0, m2, &mut inner);
                } else if ix.free(m2) >= 1 && ix.free(t) >= 1 {
                    offer(1, m2, &mut inner);
                }
            }
            // Middle hop on a new trunk: m1 needs a caster beyond hop one's.
            if ix.free(m1) > c1 {
                for (list, c) in [(&last0, 1), (&last1, 2)] {
                    if let Some(&m2) = list.iter().find(|&&m2| m2 != m1 && !ix.has_room(m1, m2)) {
                        offer(c, m2, &mut inner);
                    }
                }
            }
            if let Some((c, m2)) = inner {
                let cand = (c1 + c, m1, m2);
                if best.is_none_or(|b| cand < b) {
                    best = Some(cand);
                }
            }
            if best.is_some_and(|b| b.0 == 0) {
                break;
            }
        }
        best.map(|(_, m1, m2)| (m1, m2))
    }

    /// The original exhaustive search, kept to check `via_plans` against.
    #[cfg(test)]
    pub(super) fn via_plans_naive(&self, from: &str, to: &str, intermediates: usize, limit: usize) -> Vec<Plan> {
        let cands = self.candidates(from, to);
        let mut plans: Vec<Plan> = Vec::new();
        match intermediates {
            1 => {
                for &m in &cands {
                    if let Some(p) = self.evaluate(&[from, m, to]) {
                        plans.push(p);
                    }
                }
            }
            2 => {
                for &m1 in &cands {
                    for &m2 in &cands {
                        if m1 != m2
                            && let Some(p) = self.evaluate(&[from, m1, m2, to]) {
                                plans.push(p);
                            }
                    }
                }
            }
            _ => {}
        }
        plans.sort_by_key(Plan::new_trunks);
        plans.truncate(limit);
        plans
    }

    pub(super) fn plan_via(&self, from: &str, to: &str, intermediates: usize) -> Option<Plan> {
        self.via_plans(from, to, intermediates, 1).into_iter().next()
    }

    /// Advertise what a seeker on `from` is allowed to use to reach `to`:
    /// direct options first, then via one frame, then via two.
    pub fn allowed_trunks(&self, from: &str, to: &str, limit: usize) -> Vec<AllowedTrunk> {
        let mut out = Vec::new();
        if from == to || self.frame(from).is_none() || self.frame(to).is_none() {
            return out;
        }
        for t in self.trunks.iter().filter(|t| t.joins(from, to) && t.free() > 0) {
            out.push(AllowedTrunk {
                kind: RouteKind::Direct,
                path: vec![from.into(), to.into()],
                trunks: vec![Some(t.id.clone())],
                new_trunks_needed: 0,
                free_channels: t.free(),
            });
        }
        if self.free_casters(from) > 0 && self.free_casters(to) > 0 {
            out.push(AllowedTrunk {
                kind: RouteKind::Direct,
                path: vec![from.into(), to.into()],
                trunks: vec![None],
                new_trunks_needed: 1,
                free_channels: self.shape.channels_per_trunk,
            });
        }
        let mut via: Vec<Plan> = self.via_plans(from, to, 1, limit);
        if via.len() < limit {
            via.extend(self.via_plans(from, to, 2, limit - via.len()));
        }
        for p in via {
            let free = p
                .steps
                .iter()
                .map(|s| match &s.2 {
                    Some(id) => self.trunk(id).map(Trunk::free).unwrap_or(0),
                    None => self.shape.channels_per_trunk,
                })
                .min()
                .unwrap_or(0);
            out.push(AllowedTrunk {
                kind: RouteKind::Via,
                path: p.path(),
                trunks: p.steps.iter().map(|s| s.2.clone()).collect(),
                new_trunks_needed: p.new_trunks(),
                free_channels: free,
            });
        }
        out.truncate(limit);
        out
    }
}
