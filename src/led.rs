
/*
   Author: hiimseoll
   Date: 2026.07.29.

*/

//! WiFi 태스크가 cyw43::Control을 join() 중이라 락을 오래 잡고 있어도 메인 루프가
//! 멈추지 않도록, LED 제어는 항상 non-blocking(try_lock)으로 시도.
//! 락을 못 잡으면 그냥 건너뛰도록 (인증 로직 막힘을 방지하기 위함).

use crate::types::SharedControl;

pub async fn set(control: &'static SharedControl, on: bool) {
    if let Ok(mut ctrl) = control.try_lock() {
        ctrl.gpio_set(0, on).await;
    }
    else {
        defmt::trace!("led: control busy (wifi join in progress?), skip");
    }
}