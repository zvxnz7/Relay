//! Cooperative bulk scheduling. Transport code should service interactive traffic first.
use crate::{Error, Result, transfer::MAX_CHUNK};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Queued,
    Active,
    Paused,
    Completed,
    Failed,
    Cancelled,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Low,
    Normal,
    High,
}
#[derive(Clone, Debug)]
pub struct Job {
    pub id: Uuid,
    pub device: String,
    pub priority: Priority,
    pub state: State,
    pub bytes: u64,
    pub total: u64,
}
#[derive(Clone, Debug)]
pub struct Progress {
    pub bytes: u64,
    pub total: u64,
    pub bytes_per_second: f64,
    pub remaining: Option<Duration>,
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub active: usize,
    pub per_device: usize,
    pub bytes_per_second: Option<u64>,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            active: 2,
            per_device: 1,
            bytes_per_second: None,
        }
    }
}
pub struct TransferManager {
    limits: Limits,
    jobs: HashMap<Uuid, Job>,
    queue: VecDeque<Uuid>,
    last_device: Option<String>,
    tokens: f64,
    last_refill: Instant,
    started: HashMap<Uuid, (Instant, u64)>,
    queued_at: HashMap<Uuid, Instant>,
    credits: HashMap<Uuid, (f64, Instant)>,
}
impl TransferManager {
    pub fn new(limits: Limits, now: Instant) -> Result<Self> {
        if limits.active == 0
            || limits.active > 32
            || limits.per_device == 0
            || limits.per_device > limits.active
            || limits.bytes_per_second == Some(0)
        {
            return Err(Error::Invalid("invalid transfer limits".into()));
        }
        Ok(Self {
            tokens: limits.bytes_per_second.unwrap_or(0) as f64,
            limits,
            jobs: HashMap::new(),
            queue: VecDeque::new(),
            last_device: None,
            last_refill: now,
            started: HashMap::new(),
            queued_at: HashMap::new(),
            credits: HashMap::new(),
        })
    }
    pub fn enqueue(&mut self, device: String, priority: Priority, total: u64) -> Result<Uuid> {
        if device.is_empty() || device.len() > 256 || self.jobs.len() >= 1024 {
            return Err(Error::Limit("queued transfers"));
        }
        let id = Uuid::new_v4();
        self.jobs.insert(
            id,
            Job {
                id,
                device,
                priority,
                state: State::Queued,
                bytes: 0,
                total,
            },
        );
        self.queue.push_back(id);
        self.queued_at.insert(id, Instant::now());
        Ok(id)
    }
    pub fn job(&self, id: Uuid) -> Option<&Job> {
        self.jobs.get(&id)
    }
    /// Round-robin across devices at the highest eligible priority.
    pub fn start_next(&mut self, now: Instant) -> Option<Uuid> {
        let active = self
            .jobs
            .values()
            .filter(|j| j.state == State::Active)
            .count();
        if active >= self.limits.active {
            return None;
        }
        let mut counts = HashMap::<&str, usize>::new();
        for job in self.jobs.values().filter(|j| j.state == State::Active) {
            *counts.entry(&job.device).or_default() += 1;
        }
        let eligible = |j: &Job| {
            j.state == State::Queued
                && counts.get(j.device.as_str()).copied().unwrap_or(0) < self.limits.per_device
        };
        let score = |j: &Job| {
            (j.priority as u64).saturating_add(
                now.saturating_duration_since(self.queued_at[&j.id])
                    .as_secs()
                    / 30,
            )
        };
        let priority = self
            .queue
            .iter()
            .filter_map(|id| self.jobs.get(id))
            .filter(|j| eligible(j))
            .map(score)
            .max()?;
        let mut fallback = None;
        let mut selected = None;
        for (i, id) in self.queue.iter().enumerate() {
            let j = &self.jobs[id];
            if eligible(j) && score(j) == priority {
                fallback.get_or_insert(i);
                if self.last_device.as_deref() != Some(&j.device) {
                    selected = Some(i);
                    break;
                }
            }
        }
        let id = self.queue.remove(selected.or(fallback)?)?;
        let job = self.jobs.get_mut(&id)?;
        job.state = State::Active;
        self.queued_at.remove(&id);
        self.last_device = Some(job.device.clone());
        self.started.insert(id, (now, job.bytes));
        Some(id)
    }
    pub fn transition(&mut self, id: Uuid, state: State) -> Result<()> {
        let job = self.jobs.get_mut(&id).ok_or(Error::Denied)?;
        let allowed = matches!(
            (job.state, state),
            (
                State::Queued | State::Active,
                State::Paused | State::Cancelled | State::Failed
            ) | (State::Paused, State::Queued | State::Cancelled)
                | (State::Active, State::Completed)
        );
        if !allowed || (state == State::Completed && job.bytes != job.total) {
            return Err(Error::Invalid("invalid transfer state transition".into()));
        }
        self.queue.retain(|v| *v != id);
        if state == State::Queued {
            self.queue.push_back(id);
            self.queued_at.insert(id, Instant::now());
        } else {
            self.queued_at.remove(&id);
        }
        if state != State::Active {
            self.started.remove(&id);
            self.credits.remove(&id);
        }
        job.state = state;
        Ok(())
    }
    pub fn advance(&mut self, id: Uuid, bytes: u64) -> Result<()> {
        let job = self.jobs.get_mut(&id).ok_or(Error::Denied)?;
        if job.state != State::Active || bytes > job.total - job.bytes {
            return Err(Error::Invalid("invalid progress".into()));
        }
        job.bytes += bytes;
        Ok(())
    }
    pub fn progress(&self, id: Uuid, now: Instant) -> Result<Progress> {
        let j = self.jobs.get(&id).ok_or(Error::Denied)?;
        let speed = self.started.get(&id).map_or(0.0, |(t, initial)| {
            let elapsed = now.saturating_duration_since(*t).as_secs_f64();
            if elapsed > 0.0 {
                (j.bytes - initial) as f64 / elapsed
            } else {
                0.0
            }
        });
        Ok(Progress {
            bytes: j.bytes,
            total: j.total,
            bytes_per_second: speed,
            remaining: if speed > 0.0 {
                Duration::try_from_secs_f64((j.total - j.bytes) as f64 / speed).ok()
            } else {
                None
            },
        })
    }
    /// Return the number of bytes currently permitted. Zero means retry later.
    pub fn permit(&mut self, id: Uuid, requested: usize, now: Instant) -> Result<usize> {
        if self.jobs.get(&id).is_none_or(|j| j.state != State::Active) {
            return Err(Error::Denied);
        }
        let n = requested.min(MAX_CHUNK);
        let Some(rate) = self.limits.bytes_per_second else {
            return Ok(n);
        };
        let elapsed = now
            .saturating_duration_since(self.last_refill)
            .as_secs_f64();
        self.tokens = (self.tokens + elapsed * rate as f64).min(rate as f64);
        self.last_refill = self.last_refill.max(now);
        let active = self
            .jobs
            .values()
            .filter(|j| j.state == State::Active)
            .count()
            .max(1);
        let share = rate as f64 / active as f64;
        let (credit, last) = self.credits.entry(id).or_insert((share, now));
        *credit = (*credit + now.saturating_duration_since(*last).as_secs_f64() * share)
            .min(share.max(1.0));
        *last = (*last).max(now);
        let allowed = n.min(self.tokens as usize).min(*credit as usize);
        self.tokens -= allowed as f64;
        *credit -= allowed as f64;
        Ok(allowed)
    }
    pub fn forget(&mut self, id: Uuid) -> Result<()> {
        if self
            .jobs
            .get(&id)
            .is_none_or(|j| matches!(j.state, State::Active | State::Queued | State::Paused))
        {
            return Err(Error::Denied);
        }
        self.jobs.remove(&id);
        Ok(())
    }
}
