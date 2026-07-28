/*
    Author: hiimseoll@outlook.kr
    Date: 2026.07.28.
 */

//! GP11(PWM_SLICE5 채널B) 부저 톤 생성.

use embassy_rp::pwm::{Config as PwmConfig, Pwm};
use embassy_time::{Duration, Timer};

use crate::types::{NOTE_C3_HZ, NOTE_D3_HZ};

fn tone_config(freq_hz: u32) -> PwmConfig {
    let clock_freq_hz = embassy_rp::clocks::clk_sys_freq();
    let divider: u8 = 125;
    let top = (clock_freq_hz / (freq_hz * divider as u32)).saturating_sub(1) as u16;
    let mut c = PwmConfig::default();
    c.divider = divider.into();
    c.top = top;
    c.compare_b = top / 8; // 낮은 듀티비 = 조용한 음량
    c
}

async fn play_tone(buzzer: &mut Pwm<'static>, freq_hz: u32, duration_ms: u64) {
    let cfg = tone_config(freq_hz);
    buzzer.set_config(&cfg);
    Timer::after(Duration::from_millis(duration_ms)).await;
    let mut off = cfg.clone();
    off.compare_b = 0;
    buzzer.set_config(&off);
    Timer::after(Duration::from_millis(30)).await;
}

pub async fn play_success_tone(buzzer: &mut Pwm<'static>) {
    play_tone(buzzer, NOTE_C3_HZ, 120).await;
    play_tone(buzzer, NOTE_D3_HZ, 160).await;
}

pub async fn play_fail_tone(buzzer: &mut Pwm<'static>) {
    for _ in 0..3 {
        play_tone(buzzer, NOTE_C3_HZ, 90).await;
    }
}