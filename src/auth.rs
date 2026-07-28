/*
    Author: hiimseoll@outlook.kr
    Date: 2026.07.28.
 */

//! PIN/리듬 판정 및 인증 결과에 따른 LED/부저/OLED/서버 로깅 처리.

use core::fmt::Write as _;
use core::sync::atomic::Ordering;

use display_interface::WriteOnlyDataCommand;
use embassy_net::Stack;
use embassy_rp::pwm::Pwm;
use embassy_rp::uart::UartTx;
use embassy_time::{Duration, Timer};
use heapless::{String, Vec};

use crate::buzzer::{play_fail_tone, play_success_tone};
use crate::model;
use crate::oled::{self, Oled};
use crate::types::{
    AuthOutcome, LockoutState, SharedControl, LOCKOUT_SECS, MAX_DIGITS, MAX_RETRIES,
    REGISTERED_PIN, RESULT_DISPLAY_SECS, WIFI_CONNECTED,
};
use crate::wifi::log_event;

pub async fn handle_submit<DI>(
    press_ts: &mut Vec<u64, MAX_DIGITS>,
    release_ts: &mut Vec<u64, MAX_DIGITS>,
    digits: &mut Vec<u8, MAX_DIGITS>,
    uart_tx: &mut UartTx<'static, embassy_rp::uart::Blocking>,
    control: &'static SharedControl,
    buzzer: &mut Pwm<'static>,
    stack: Stack<'static>,
    display: &mut Oled<DI>,
    lockout: &mut LockoutState,
) where
    DI: WriteOnlyDataCommand,
{
    let outcome = send_and_reset(press_ts, release_ts, digits, uart_tx).await;
    match outcome {
        AuthOutcome::Success => {
            defmt::info!("access granted");
            control.lock().await.gpio_set(0, false).await;
            play_success_tone(buzzer).await;
            lockout.retries_left = MAX_RETRIES;
            log_event(stack, true, false, false, None, lockout.retries_left).await;

            let wifi = WIFI_CONNECTED.load(Ordering::Relaxed);
            let _ = oled::render_screen(display, "AUTH SUCCESS", "retry left", lockout.retries_left, wifi, 0);
            Timer::after(Duration::from_secs(RESULT_DISPLAY_SECS)).await;
        }
        AuthOutcome::WrongPin => {
            defmt::warn!("PIN mismatch");
            blink_anomaly(control).await;
            play_fail_tone(buzzer).await;
            lockout.retries_left = lockout.retries_left.saturating_sub(1);
            log_event(stack, false, true, false, None, lockout.retries_left).await;
            show_failure(display, lockout).await;
        }
        AuthOutcome::RhythmAnomaly(error) => {
            defmt::warn!("cadence anomaly, reconstruction error = {}", error);
            blink_anomaly(control).await;
            play_fail_tone(buzzer).await;
            lockout.retries_left = lockout.retries_left.saturating_sub(1);
            log_event(stack, false, false, true, Some(error), lockout.retries_left).await;
            show_failure(display, lockout).await;
        }
        AuthOutcome::Empty => {
            control.lock().await.gpio_set(0, false).await;
        }
    }

    let wifi = WIFI_CONNECTED.load(Ordering::Relaxed);
    let _ = oled::render_screen(display, "READY", "retry left", lockout.retries_left, wifi, 0);
}

/// 실패 결과 표시: 남은 횟수 > 0이면 짧게 보여주고, 0이면 잠금 카운트다운(입력 무시) 후 리셋.
/// 카운트 차감과 로깅은 이미 handle_submit에서 끝난 뒤 호출되므로, 여기서는 표시만 담당.
async fn show_failure<DI>(display: &mut Oled<DI>, lockout: &mut LockoutState)
where
    DI: WriteOnlyDataCommand,
{
    let wifi = WIFI_CONNECTED.load(Ordering::Relaxed);

    if lockout.retries_left == 0 {
        for secs_left in (1..=LOCKOUT_SECS).rev() {
            let _ = oled::render_screen(display, "LOCKED", "time left", secs_left as u8, wifi, 0);
            Timer::after(Duration::from_secs(1)).await;
        }
        lockout.retries_left = MAX_RETRIES;
    } else {
        let _ = oled::render_screen(display, "AUTH FAILED", "retry left", lockout.retries_left, wifi, 0);
        Timer::after(Duration::from_secs(RESULT_DISPLAY_SECS)).await;
    }
}

async fn send_and_reset(
    press_ts: &mut Vec<u64, MAX_DIGITS>,
    release_ts: &mut Vec<u64, MAX_DIGITS>,
    digits: &mut Vec<u8, MAX_DIGITS>,
    uart_tx: &mut UartTx<'static, embassy_rp::uart::Blocking>,
) -> AuthOutcome {
    let n = press_ts.len().min(release_ts.len());
    if n == 0 {
        press_ts.clear();
        release_ts.clear();
        digits.clear();
        return AuthOutcome::Empty;
    }

    let mut line: String<256> = String::new();
    let _ = write!(line, "{}", n);

    let mut dwells: Vec<u64, MAX_DIGITS> = Vec::new();
    for i in 0..n {
        let dwell = release_ts[i].wrapping_sub(press_ts[i]);
        let _ = dwells.push(dwell);
        let _ = write!(line, ",{}", dwell);
    }
    let mut intervals: Vec<u64, MAX_DIGITS> = Vec::new();
    for i in 1..n {
        let interval = press_ts[i].wrapping_sub(press_ts[i - 1]);
        let _ = intervals.push(interval);
        let _ = write!(line, ",{}", interval);
    }
    let _ = line.push('\n');
    let _ = uart_tx.blocking_write(line.as_bytes());

    // 등록된 PIN은 4자리 고정 — 자릿수부터 다르면 바로 오류 처리.
    let pin_ok = n == 4
        && digits.len() == 4
        && (0..4).all(|i| digits[i] == REGISTERED_PIN[i]);

    let outcome = if !pin_ok {
        AuthOutcome::WrongPin
    } else {
        let mut raw = [0f32; model::FEATURE_LEN];
        for i in 0..4 {
            raw[i] = dwells[i] as f32;
        }
        for i in 0..3 {
            raw[4 + i] = intervals[i] as f32;
        }
        let (anomalous, error) = model::is_anomalous(&raw);
        if anomalous {
            AuthOutcome::RhythmAnomaly(error)
        } else {
            AuthOutcome::Success
        }
    };

    press_ts.clear();
    release_ts.clear();
    digits.clear();
    outcome
}

async fn blink_anomaly(control: &'static SharedControl) {
    for _ in 0..3 {
        control.lock().await.gpio_set(0, true).await;
        Timer::after(Duration::from_millis(100)).await;
        control.lock().await.gpio_set(0, false).await;
        Timer::after(Duration::from_millis(100)).await;
    }
}