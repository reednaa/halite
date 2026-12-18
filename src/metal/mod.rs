mod shader;

use crate::{
    Batch, Candidate, FactoryJob, Goal, Method, Rank,
    keccak::{SaltInput, create2_template, prepare},
};
use anyhow::{Context, Result, anyhow, ensure};
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_foundation::NSString;
use objc2_metal::*;
use std::{cell::RefCell, ptr::NonNull};
type Pool = RefCell<Vec<Object<dyn MTLBuffer>>>;

type Object<T> = Retained<ProtocolObject<T>>;

#[repr(C, align(8))]
struct Params {
    base: [[u32; 2]; 25],
    template: [[u32; 2]; 11],
    start: u32,
    floor: u32,
    audit_offset: u32,
    reserved: u32,
}

pub struct Gpu {
    job: FactoryJob,
    input: Option<SaltInput>,
    template: [[u32; 2]; 11],
    goal: Goal,
    queue: Object<dyn MTLCommandQueue>,
    pipeline: Object<dyn MTLComputePipelineState>,
    device: Object<dyn MTLDevice>,
    group_size: usize,
}

pub struct Stream<'a> {
    gpu: &'a Gpu,
    pool: Pool,
}

pub struct Pending<'a> {
    batch: Batch,
    floor: u32,
    goal: &'a Goal,
    command: Object<dyn MTLCommandBuffer>,
    output: Object<dyn MTLBuffer>,
    job: &'a FactoryJob,
    pool: &'a Pool,
}

fn size(width: usize) -> MTLSize {
    MTLSize {
        width,
        height: 1,
        depth: 1,
    }
}

impl Gpu {
    pub fn new(job: impl Into<FactoryJob>, goal: &Goal) -> Result<Self> {
        let job = job.into();
        let input = SaltInput::new(&job);
        let template = create2_template(&job.factory().deployment).map(shader::split);
        let source = shader::source(
            goal,
            input.map(|s| s.prepare(0).offset),
            job.factory().method == Method::Create3,
        );
        autoreleasepool(|_| {
            let device = MTLCreateSystemDefaultDevice().context("no Metal device visible")?;
            let queue = device.newCommandQueue().context("creating Metal queue")?;
            let library = device
                .newLibraryWithSource_options_error(&NSString::from_str(&source), None)
                .map_err(|e| anyhow!("compiling Metal shader: {e}"))?;
            let function = library
                .newFunctionWithName(&NSString::from_str("search"))
                .context("finding Metal search function")?;
            let pipeline = device
                .newComputePipelineStateWithFunction_error(&function)
                .map_err(|e| anyhow!("creating Metal pipeline: {e}"))?;
            let group_size = pipeline.maxTotalThreadsPerThreadgroup().min(128);
            ensure!(
                pipeline.threadExecutionWidth() == 32 && group_size.is_multiple_of(32),
                "expected Metal with 32-thread SIMD groups"
            );
            let gpu = Self {
                job,
                input,
                template,
                goal: goal.clone(),
                queue,
                pipeline,
                device,
                group_size,
            };
            gpu.self_test()?;
            Ok(gpu)
        })
    }

    // Exercise a nonzero high word and a low-byte carry. Even when a rare
    // goal has no hits, every address must agree with independent Keccak.
    fn self_test(&self) -> Result<()> {
        let batch = Batch::new(0xa5c3_0f69_0123_45f0, 32);
        let stream = self.stream();
        let pending = stream.dispatch(batch, 0, true)?;
        let actual = pending.read()?;
        let mut expected: Option<Candidate> = None;
        for i in 0..batch.len {
            let counter = batch.start + u64::from(i);
            let address = self.job.address(counter);
            let mut padded = [0; 24];
            padded[4..].copy_from_slice(&address);
            let mut words = [0u32; 6];
            for (pair, bytes) in words.chunks_exact_mut(2).zip(padded.chunks_exact(8)) {
                pair.copy_from_slice(&shader::split(u64::from_le_bytes(
                    bytes.try_into().unwrap(),
                )));
            }
            words[0] >>= 16;
            words[1] >>= 16;
            // SAFETY: read() waited for completion. Audit dispatches allocate
            // six additional initialized words per thread after the results.
            let got = unsafe {
                pending
                    .output
                    .contents()
                    .cast::<u32>()
                    .as_ptr()
                    .add(result_words(&self.goal, batch) + 6 * i as usize)
                    .cast::<[u32; 6]>()
                    .read()
            };
            ensure!(got == words, "Metal self-test failed at counter {counter}");
            let score = self.goal.score(&address);
            if self.goal.matches(&address) && expected.is_none_or(|old| score > old.score) {
                expected = Some(Candidate { counter, score });
            }
        }
        ensure!(
            actual == expected,
            "Metal self-test expected {expected:?}, got {actual:?}"
        );
        Ok(())
    }

    pub fn name(&self) -> String {
        self.device.name().to_string()
    }

    pub fn stream(&self) -> Stream<'_> {
        Stream {
            gpu: self,
            pool: Pool::default(),
        }
    }
}

/// A leading run has 41 possible scores, including zero. Pattern searches
/// use the same layout with a single score. Both need just the lowest
/// offset for each score, even across different SIMD groups.
fn offset_slots(goal: &Goal) -> usize {
    if goal.is_leading() { 41 } else { 1 }
}

fn result_words(goal: &Goal, batch: Batch) -> usize {
    if goal.is_zeros() {
        1 + 2 * (batch.len as usize).div_ceil(32)
    } else {
        offset_slots(goal)
    }
}

impl Stream<'_> {
    pub fn submit(&self, batch: Batch, floor: u32) -> Result<Pending<'_>> {
        self.dispatch(batch, floor, false)
    }

    fn dispatch(&self, batch: Batch, floor: u32, audit: bool) -> Result<Pending<'_>> {
        autoreleasepool(|_| {
            let words = result_words(&self.gpu.goal, batch);
            let params = Params {
                base: match self.gpu.input {
                    Some(input) => input.prepare(batch.high()).lanes,
                    None => prepare(&self.gpu.job.raw(), batch.high()),
                }
                .map(shader::split),
                template: self.gpu.template,
                start: batch.start as u32,
                floor,
                audit_offset: if audit { words as u32 } else { 0 },
                reserved: 0,
            };
            let bytes = 4 * (words + if audit { 6 * batch.len as usize } else { 0 });
            let (initial, clear) = if self.gpu.goal.is_zeros() {
                (0, if audit { bytes } else { 4 })
            } else {
                (0xff, bytes)
            };
            let reuse = self.pool.borrow_mut().pop().filter(|b| b.length() >= bytes);
            let output = reuse
                .or_else(|| {
                    self.gpu
                        .device
                        .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
                })
                .context("allocating Metal result buffer")?;
            let command = self
                .gpu
                .queue
                .commandBuffer()
                .context("creating Metal command buffer")?;
            let encoder = command
                .computeCommandEncoder()
                .context("creating Metal encoder")?;
            encoder.setComputePipelineState(&self.gpu.pipeline);
            // SAFETY: buffer 0 is copied immediately from the initialized repr(C)
            // params. Buffer 1 has a count and room for one two-word entry
            // per SIMD group, or one atomic minimum offset per score.
            // This is a new shared buffer, with no command in flight using it.
            unsafe {
                output
                    .contents()
                    .cast::<u8>()
                    .as_ptr()
                    .write_bytes(initial, clear);
                encoder.setBytes_length_atIndex(
                    NonNull::from(&params).cast(),
                    size_of::<Params>(),
                    0,
                );
                encoder.setBuffer_offset_atIndex(Some(&output), 0, 1);
            }
            encoder.dispatchThreads_threadsPerThreadgroup(
                size(batch.len as usize),
                size(self.gpu.group_size),
            );
            encoder.endEncoding();
            command.commit();
            Ok(Pending {
                job: &self.gpu.job,
                pool: &self.pool,
                batch,
                floor,
                goal: &self.gpu.goal,
                command,
                output,
            })
        })
    }
}

impl Pending<'_> {
    pub fn wait(self) -> Result<Option<Candidate>> {
        let result = self.read()?;
        self.pool.borrow_mut().push(self.output);
        Ok(result)
    }
    fn read(&self) -> Result<Option<Candidate>> {
        autoreleasepool(|_| {
            self.command.waitUntilCompleted();
            ensure!(
                self.command.status() == MTLCommandBufferStatus::Completed,
                "Metal command failed: {:?}",
                self.command.error()
            );
            if self.goal.is_zeros() {
                return self.score_ties();
            }
            // SAFETY: submit initialized all slots. The command has finished
            // writing and only this pending result owns the buffer.
            let offsets = unsafe {
                std::slice::from_raw_parts(
                    self.output.contents().cast::<u32>().as_ptr(),
                    offset_slots(self.goal),
                )
            };
            let Some(score) = offsets.iter().rposition(|&offset| offset != u32::MAX) else {
                return Ok(None);
            };
            let offset = offsets[score];
            ensure!(
                offset < self.batch.len && (!self.goal.is_leading() || score as u32 >= self.floor),
                "Metal returned an invalid result"
            );
            Ok(Some(Candidate {
                counter: self.batch.start + u64::from(offset),
                score: score as u32,
            }))
        })
    }

    fn score_ties(&self) -> Result<Option<Candidate>> {
        // SAFETY: the command has completed and its shared output is ours.
        let ptr = self.output.contents().cast::<u32>().as_ptr();
        let len = unsafe { ptr.read() } as usize;
        ensure!(
            len <= (self.batch.len as usize).div_ceil(32),
            "invalid Metal candidate count"
        );
        if len == 0 {
            return Ok(
                (self.floor == 0 && self.goal.ranked_prefix() == Some("")).then_some(Candidate {
                    counter: self.batch.start,
                    score: 0,
                }),
            );
        }
        // SAFETY: each SIMD group produced one two-word record at most.
        let groups = unsafe { std::slice::from_raw_parts(ptr.add(1).cast::<[u32; 2]>(), len) };
        let max = groups.iter().map(|g| g[0] >> 27).max().unwrap();
        let mut best: Option<Candidate> = None;
        for &[packed, mut bits] in groups {
            if packed >> 27 != max {
                continue;
            }
            let base = packed << 5;
            while bits != 0 {
                let i = base + bits.trailing_zeros();
                ensure!(i < self.batch.len, "invalid Metal result index");
                let counter = self.batch.start + u64::from(i);
                let r = Rank::of(&self.job.address(counter));
                ensure!(
                    u32::from(r.total) == max,
                    "Metal byte count disagrees with CPU for {counter}"
                );
                let score = r.score();
                if score >= self.floor
                    && best.is_none_or(|old| {
                        score > old.score || (score == old.score && counter < old.counter)
                    })
                {
                    best = Some(Candidate { counter, score });
                }
                bits &= bits - 1;
            }
        }
        Ok(best)
    }
}
