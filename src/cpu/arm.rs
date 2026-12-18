use super::{chain::Chain, neon};
use crate::{
    Address, Batch, Candidate, FactoryJob, Goal, Job, Method,
    goal::Filter,
    keccak::{SaltInput, prepare},
};

fn address([a, b, c]: [u64; 3]) -> Address {
    let mut bytes = [0; 20];
    bytes[..4].copy_from_slice(&a.to_le_bytes()[4..]);
    bytes[4..12].copy_from_slice(&b.to_le_bytes());
    bytes[12..].copy_from_slice(&c.to_le_bytes());
    bytes
}

enum Inclusion {
    Short(neon::Short),
    Words([u16; 2]),
}

impl Inclusion {
    fn new(text: &str) -> Self {
        if text.len() <= 4 {
            return Self::Short(neon::Short::new(text));
        }
        // A match always contains one of these two aligned byte pairs.
        let word = |offset| {
            u16::from_str_radix(&text[offset..offset + 4], 16)
                .unwrap()
                .swap_bytes()
        };
        Self::Words([word(0), word(1)])
    }
}

pub struct Cpu {
    job: Job,
    create3: bool,
    salt_input: Option<SaltInput>,
    goal: Goal,
    filters: Vec<Filter>,
    contains: Option<Inclusion>,
}

impl Cpu {
    // A single necessary lane comparison can reject all eight candidates
    // before any address is unpacked. Inclusion has multiple possible
    // alignments and uses its own prefilter instead.
    fn probe(&self, floor: u32) -> Option<(usize, u64, u64)> {
        if self.contains.is_some() {
            return None;
        }
        let mut filter = self.filters.first().copied().unwrap_or_default();
        // Only bits constrained to the same value in every alternative
        // can reject an entire block before testing individual masks.
        for other in self.filters.iter().skip(1) {
            for i in 0..3 {
                filter.mask[i] &= other.mask[i] & !(filter.value[i] ^ other.value[i]);
                filter.value[i] &= filter.mask[i];
            }
        }
        if self.goal.is_leading() && floor != 0 {
            let start = self.goal.ranked_prefix().unwrap().len();
            let zeros = "0000000000000000000000000000000000000000";
            let digits = (floor as usize).min(zeros.len() - start);
            filter.put(start, &zeros[..digits]).unwrap();
        }
        let i = (0..3).max_by_key(|&i| filter.mask[i].count_ones()).unwrap();
        (filter.mask[i] != 0).then_some((i, filter.mask[i], filter.value[i]))
    }

    pub fn new(job: impl Into<FactoryJob>, goal: &Goal) -> Self {
        let job = job.into();
        Self {
            job: job.raw(),
            create3: job.factory().method == Method::Create3,
            salt_input: SaltInput::new(&job),
            goal: goal.clone(),
            filters: goal.filters(),
            contains: goal.inclusion().map(Inclusion::new),
        }
    }

    pub fn search(&self, batch: Batch, floor: u32) -> Option<Candidate> {
        let mut block = neon::Block::new(prepare(&self.job, batch.high()));
        if !self.create3 && self.salt_input.is_none() {
            return self.scan(batch, floor, &mut block, neon::Block::hash);
        }
        let input = self.salt_input.map(|salt| salt.prepare(batch.high()));
        let mut chain = Chain::new(block, input, &self.job.deployment, self.create3);
        self.scan(batch, floor, &mut chain, Chain::hash)
    }

    fn scan<B>(
        &self,
        batch: Batch,
        floor: u32,
        block: &mut B,
        hash: impl Fn(&mut B, u32) -> &[neon::Pair; 4],
    ) -> Option<Candidate> {
        let mut best = None;
        let mut threshold = floor;
        let count_zeros = self.filters.is_empty() && self.goal.is_zeros();
        let probe = self.probe(floor);
        if count_zeros && floor == 0 {
            best = Some(Candidate {
                counter: batch.start,
                score: 0,
            });
            threshold = 1;
        }
        for i in (0..batch.len).step_by(neon::WIDTH) {
            let pairs = hash(block, batch.start as u32 + i);
            if count_zeros && neon::zeros(pairs) < ((threshold >> 18) as u8).max(1) {
                continue;
            }
            if let Some((lane, mask, value)) = probe
                && !neon::any_match(pairs, lane, mask, value)
            {
                continue;
            }
            for (row, &pair) in pairs.iter().enumerate() {
                let hits = match &self.contains {
                    Some(Inclusion::Short(short)) => {
                        let hits = short.matches(pair);
                        if hits == [false; 2] {
                            continue;
                        }
                        Some(hits)
                    }
                    Some(Inclusion::Words(words)) if !neon::possible(pair, *words) => continue,
                    _ => None,
                };
                let pair = neon::unpack(pair);
                for (index, lanes) in pair.into_iter().enumerate() {
                    let slot = 2 * row + index;
                    if slot as u32 >= batch.len - i {
                        break;
                    }
                    let counter = batch.start + u64::from(i + slot as u32);
                    if let Some(hits) = hits {
                        if !hits[index] {
                            continue;
                        }
                    } else if !self.filters.is_empty()
                        && !self
                            .filters
                            .iter()
                            .any(|f| (0..3).all(|i| lanes[i] & f.mask[i] == f.value[i]))
                    {
                        continue;
                    }
                    if self.goal.is_ranked() {
                        let score = self.goal.score(&address(lanes));
                        if score >= threshold {
                            best = Some(Candidate { counter, score });
                            threshold = score + 1;
                        }
                    } else if best.is_none() {
                        best = Some(Candidate { counter, score: 0 });
                    }
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Deployment, FOUNDRY, keccak256};

    fn demo() -> Job {
        Job {
            deployment: Deployment {
                deployer: FOUNDRY,
                init_code_hash: keccak256(&[0]),
            },
            salt_prefix: [0; 24],
        }
    }

    #[test]
    fn probe_accepts_every_matching_lane_and_leading_floor() {
        let job = demo();
        let mut block = neon::Block::new(prepare(&job, 0));
        let pairs = block.hash(0);
        for (row, pair) in pairs.iter().enumerate() {
            for (half, lanes) in neon::unpack(*pair).into_iter().enumerate() {
                let counter = (2 * row + half) as u64;
                let text = hex::encode(job.address(counter));
                for n in 1..=40 {
                    for goal in [
                        Goal::ends(Some(&text[..n]), None).unwrap(),
                        Goal::ends(None, Some(&text[40 - n..])).unwrap(),
                        Goal::most_leading_zeros(Some(&text[..n])).unwrap(),
                    ] {
                        let floor = goal.score(&address(lanes));
                        let (i, mask, value) = Cpu::new(job, &goal).probe(floor).unwrap();
                        assert_eq!(lanes[i] & mask, value);
                        assert!(neon::any_match(pairs, i, mask, value));
                    }
                }
            }
        }
    }

    #[test]
    fn no_match_in_padding() {
        let job = demo();
        for len in 1..=neon::WIDTH as u32 {
            let start = u64::MAX - u64::from(len - 1);
            let batch = Batch::new(start, len);
            // The final valid result moves through each of the six
            // vector slots and both scalar slots. Wrapped low words are
            // speculative work only and must never be returned.
            for slot in 0..neon::WIDTH as u32 {
                let low = (start as u32).wrapping_add(slot);
                let counter = 0xffff_ffff_0000_0000 | u64::from(low);
                let text = hex::encode(job.address(counter));
                let goal = Goal::ends(Some(&text), None).unwrap();
                let hit = Cpu::new(job, &goal).search(batch, 0);
                assert_eq!(hit.map(|c| c.counter), (slot < len).then_some(counter));
            }
        }
    }

    #[test]
    fn chained_lanes_match_full_hashes() {
        use crate::{Factory, SaltDerivation};
        let mut job = demo();
        job.salt_prefix = std::array::from_fn(|i| (i * 71 + 3) as u8);
        for size in (0..=140)
            .map(Some)
            .chain([None, Some(240), Some(511), Some(4096)])
        {
            for create3 in [false, true] {
                let mut factory = Factory::from(job.deployment);
                if create3 {
                    factory.method = Method::Create3;
                }
                if let Some(n) = size {
                    factory.derivation =
                        SaltDerivation::Keccak((0..n).map(|i| (i * 71) as u8).collect());
                }
                let resolved = factory.job(job.salt_prefix).unwrap();
                for high in [0, 0x1234_5678, u32::MAX] {
                    let block = neon::Block::new(prepare(&job, high));
                    let input = SaltInput::new(&resolved).map(|s| s.prepare(high));
                    let mut chain = Chain::new(block, input, &job.deployment, create3);
                    for low in [0, 253, 0x1234_abcd, u32::MAX - 7] {
                        for (i, lanes) in chain
                            .hash(low)
                            .iter()
                            .copied()
                            .flat_map(neon::unpack)
                            .enumerate()
                        {
                            let n = (u64::from(high) << 32) + u64::from(low) + i as u64;
                            assert_eq!(
                                address(lanes),
                                resolved.address(n),
                                "prefix {size:?} create3={create3} counter={n:x}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_byte_matches_reference() {
        let mut job = demo();
        for high in [0, 1, 0x13579bdf, 0xffffffff] {
            let mut block = neon::Block::new(prepare(&job, high));
            for low in (0..1024).chain([0x12345678, 0x7fffffff, 0xfffefdfc, 0xfffffff8]) {
                let hashes = block.hash(low);
                for (i, h) in hashes
                    .iter()
                    .copied()
                    .flat_map(neon::unpack)
                    .take(neon::WIDTH)
                    .enumerate()
                {
                    let counter = (u64::from(high) << 32) + u64::from(low) + i as u64;
                    assert_eq!(address(h), job.address(counter), "counter={counter:x}");
                }
            }
            job.salt_prefix = job.deployment.init_code_hash[..24].try_into().unwrap();
            job.deployment.deployer = job.address(0);
            job.deployment.init_code_hash = keccak256(&job.salt_prefix);
        }
    }
}
