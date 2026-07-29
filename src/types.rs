/*
    Author: hiimseoll@outlook.kr
    Date: 2026.07.28.
 */

//! 공용 상수, 타입, 공유 상태 정의. 다른 모듈은 이 파일의 정의를 그대로 가져다 쓴다.

use core::sync::atomic::AtomicBool;
use embassy_net::Ipv4Address;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_time::{Duration, Instant};
use heapless::Deque;

// --- 키패드 ---
pub const ROWS: usize = 4;
pub const COLS: usize = 4;
pub const DEBOUNCE_MS: u64 = 15;
pub const MAX_DIGITS: usize = 8;
pub const UNUSED: char = ' ';

// 행0(S1~4)=미사용, 행1(S5~8), 행2(S9~12), 행3(S13~16)
pub const KEYMAP: [[char; COLS]; ROWS] = [
    [UNUSED, UNUSED, UNUSED, UNUSED],
    ['3', '6', '9', '#'],
    ['2', '5', '8', '0'],
    ['1', '4', '7', '*'],
];

// --- 인증 ---
// TODO: 실제 등록한 4자리 PIN으로 교체
pub const REGISTERED_PIN: [u8; 4] = [1, 2, 2, 1];

pub enum AuthOutcome {
    Empty,
    Success,
    WrongPin,
    RhythmAnomaly(f32),
}

#[derive(Clone, Copy, PartialEq)]
pub enum AuthMode {
    StrictAuthMode,
    DuressDetectMode,
}

// --- 재시도 제한 / 잠금 ---
pub const MAX_RETRIES: u8 = 5;
pub const RESULT_DISPLAY_SECS: u64 = 3;
pub const LOCKOUT_SECS: u64 = 30;

pub struct LockoutState {
    pub retries_left: u8,
}

impl LockoutState {
    pub const fn new() -> Self {
        Self {
            retries_left: MAX_RETRIES,
        }
    }
}

// --- 부저 ---
pub const NOTE_C3_HZ: u32 = 131; // 도
pub const NOTE_D3_HZ: u32 = 196; // 솔

// --- WiFi / 서버 ---
// TODO: 실제 AP 정보로 교체
pub const WIFI_SSID: &str = "KCCI601";
pub const WIFI_PASSWORD: &str = "@kcci601@";
pub const WIFI_RETRY_INTERVAL: Duration = Duration::from_secs(5); // 일단 짧게, 안정화되면 늘릴 것

pub const SERVER_ADDR: Ipv4Address = Ipv4Address::new(34, 168, 134, 105);
pub const SERVER_PORT: u16 = 8080;
pub const SERVER_HOST_HEADER: &str = "34.168.134.105:8080";

pub type SharedControl = Mutex<NoopRawMutex, cyw43::Control<'static>>;

pub static WIFI_CONNECTED: AtomicBool = AtomicBool::new(false);

pub const ACTIVE_POLL_INTERVAL: Duration = Duration::from_micros(200);
pub const IDLE_POLL_INTERVAL: Duration = Duration::from_millis(20);

pub const EVENT_BUFFER_CAPACITY: usize = 10;

pub struct BufferedEvent {
    pub lock_unlocked: bool,
    pub wrong_pin: bool,
    pub wrong_rhythm: bool,
    pub reconstruction_error: Option<f32>,
    pub retry_count: u8,
    pub occurred_at: Instant,
}

pub static EVENT_BUFFER: Mutex<CriticalSectionRawMutex, Deque<BufferedEvent, EVENT_BUFFER_CAPACITY>> =
    Mutex::new(Deque::new());