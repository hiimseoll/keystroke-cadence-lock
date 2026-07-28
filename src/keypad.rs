/*
    Author: hiimseoll@outlook.kr
    Date: 2026.07.28.
 */

//! 4x4 매트릭스 키패드 스캔 및 키 입력 처리.

use embassy_rp::gpio::{Input, Output};
use embassy_rp::uart::UartTx;
use embassy_time::{Duration, Timer};
use heapless::Vec;

use crate::types::{SharedControl, COLS, KEYMAP, MAX_DIGITS, ROWS, UNUSED};

pub async fn scan_matrix(
    row_pins: &mut [Output<'static>; ROWS],
    col_pins: &[Input<'static>; COLS],
) -> Option<char> {
    for (r, row) in row_pins.iter_mut().enumerate() {
        row.set_high();
        Timer::after(Duration::from_micros(5)).await;

        for (c, col) in col_pins.iter().enumerate() {
            if col.is_high() {
                row.set_low();
                let k = KEYMAP[r][c];
                if k == UNUSED {
                    return None;
                }
                return Some(k);
            }
        }
        row.set_low();
    }
    None
}

pub async fn handle_key(
    k: char,
    press_time: u64,
    recording: &mut bool,
    press_ts: &mut Vec<u64, MAX_DIGITS>,
    digits: &mut Vec<u8, MAX_DIGITS>,
    control: &'static SharedControl,
    uart_tx: &mut UartTx<'static, embassy_rp::uart::Blocking>,
) {
    match k {
        '*' => {
            press_ts.clear();
            digits.clear();
            *recording = true;
            control.lock().await.gpio_set(0, true).await;
            let _ = uart_tx.blocking_write(b"TEST\n");
        }
        '#' => {
            // release 시점에서 최종 처리 (메인 루프의 None 분기에서 처리됨)
        }
        c if c.is_ascii_digit() && *recording => {
            if !press_ts.is_full() {
                let _ = press_ts.push(press_time);
            }
            if !digits.is_full() {
                let _ = digits.push(c as u8 - b'0');
            }
        }
        _ => {
            // UNUSED 키 등은 무시
        }
    }
}