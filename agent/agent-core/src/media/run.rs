//! Runs the browser connection of one session: frames in from whoever captures, commands out.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

use super::{
    link::Command,
    session::Transport,
    transfer::{REPORTS_LIMIT, Report},
};

/// Transfers waiting for the service, which collects them every few seconds.
pub type Reports = Arc<Mutex<VecDeque<Report>>>;

fn keep_reports(transport: &mut Transport, reports: &Reports) {
    let mut queue = reports.lock().unwrap_or_else(|e| e.into_inner());
    while let Some(report) = transport.next_report() {
        if queue.len() < REPORTS_LIMIT {
            queue.push_back(report);
        }
    }
}

/// Blocks until the session ends. `deliver` hands a command to the capturing side and says
/// whether that side is still there.
pub fn run(
    mut transport: Transport,
    frames: &Receiver<Vec<u8>>,
    mut deliver: impl FnMut(Command) -> bool,
    stop: &AtomicBool,
    reports: &Reports,
) {
    while !stop.load(Ordering::Acquire) {
        if transport
            .drive(Instant::now() + Duration::from_millis(5))
            .is_err()
        {
            break;
        }
        loop {
            match frames.try_recv() {
                Ok(message) => {
                    if transport.worker_message(&message).is_err() {
                        break;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    transport.stop();
                    break;
                }
            }
        }
        let mut pending: Vec<Command> = std::iter::from_fn(|| transport.next_command()).collect();
        pending.extend(std::iter::from_fn(|| transport.next_input()).map(Command::Input));
        keep_reports(&mut transport, reports);
        for command in pending {
            // Input that was on its way when the permission ended goes nowhere.
            if stop.load(Ordering::Acquire) {
                break;
            }
            if !deliver(command) {
                transport.stop();
                keep_reports(&mut transport, reports);
                return;
            }
        }
        if transport.is_stopped() {
            break;
        }
    }
    transport.stop();
    keep_reports(&mut transport, reports);
    while let Some(command) = transport.next_command() {
        let _ = deliver(command);
    }
}
