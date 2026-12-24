// Animaciones cortas (ease-out cúbico) por clave, sin timers cuando no hay movimiento.
use std::time::{Duration, Instant};

use windows_sys::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
};

pub const FRAME_MS: u32 = 15;
pub const FAST_MS: u32 = 120; // hover y presión
pub const MOVE_MS: u32 = 180; // interruptores y pestañas

pub struct Anims<K> {
    items: Vec<Item<K>>,
    now: Instant,
    enabled: bool,
}

struct Item<K> {
    key: K,
    from: f32,
    to: f32,
    start: Instant,
    ms: u32,
    seen: bool,
}

impl<K> Item<K> {
    fn eval(&self, now: Instant) -> f32 {
        if self.ms == 0 || self.from == self.to {
            return self.to;
        }
        let dur = Duration::from_millis(self.ms as u64);
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= dur {
            return self.to;
        }
        let t = (elapsed.as_secs_f64() / dur.as_secs_f64()).clamp(0.0, 1.0) as f32;
        if t >= 1.0 {
            return self.to;
        }
        let inv = 1.0 - t;
        let ease = 1.0 - inv * inv * inv;
        self.from + (self.to - self.from) * ease
    }

    fn is_moving(&self, now: Instant) -> bool {
        self.ms > 0
            && self.from != self.to
            && now.saturating_duration_since(self.start) < Duration::from_millis(self.ms as u64)
    }
}

impl<K: Copy + PartialEq> Anims<K> {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            now: Instant::now(),
            enabled: true,
        }
    }

    /// Inicia un fotograma marcando todas las claves como no vistas.
    pub fn begin(&mut self, now: Instant, enabled: bool) {
        self.now = now;
        self.enabled = enabled;
        for it in &mut self.items {
            it.seen = false;
        }
    }

    /// Devuelve el valor interpolado de `key` hacia `target`.
    pub fn value(&mut self, key: K, target: f32, ms: u32) -> f32 {
        if let Some(it) = self.items.iter_mut().find(|it| it.key == key) {
            it.seen = true;
            if !self.enabled {
                it.from = target;
                it.to = target;
                it.start = self.now;
                it.ms = 0;
                return target;
            }
            if it.to != target {
                it.from = it.eval(self.now);
                it.to = target;
                it.start = self.now;
                it.ms = ms;
            }
            return it.eval(self.now);
        }
        self.items.push(Item {
            key,
            from: target,
            to: target,
            start: self.now,
            ms: 0,
            seen: true,
        });
        target
    }

    /// Descarta claves no vistas y devuelve true si alguna sigue moviéndose.
    pub fn end(&mut self) -> bool {
        self.items.retain(|it| it.seen);
        if !self.enabled {
            return false;
        }
        let mut moving = false;
        for it in &mut self.items {
            if it.is_moving(self.now) {
                moving = true;
            } else {
                it.from = it.to;
                it.ms = 0;
            }
        }
        moving
    }
}

/// Respeta la preferencia de animaciones de Windows; true si falla la consulta.
pub fn system_enabled() -> bool {
    let mut enabled: i32 = 1;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            &mut enabled as *mut i32 as *mut _,
            0,
        )
    };
    ok == 0 || enabled != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_use_is_settled() {
        let base = Instant::now();
        let mut an = Anims::new();
        an.begin(base, true);
        assert_eq!(an.value(1u8, 0.5, FAST_MS), 0.5);
        assert!(!an.end());
    }

    #[test]
    fn retarget_mid_flight_has_no_jump() {
        let base = Instant::now();
        let mut an = Anims::new();
        an.begin(base, true);
        assert_eq!(an.value(1u8, 0.0, 100), 0.0);
        assert!(!an.end());

        // Inicia hacia 1.0
        an.begin(base, true);
        assert_eq!(an.value(1u8, 1.0, 100), 0.0);
        assert!(an.end());

        // A mitad de camino (50 ms): 1 - 0.5^3 = 0.875
        let mid = base + Duration::from_millis(50);
        an.begin(mid, true);
        let at_mid = an.value(1u8, 1.0, 100);
        assert!((at_mid - 0.875).abs() < 1e-4);
        assert!(an.end());

        // Redirige a 0.0 en el mismo instante: sin salto
        an.begin(mid, true);
        let retargeted = an.value(1u8, 0.0, 100);
        assert!((retargeted - at_mid).abs() < 1e-6);
        assert!(an.end());

        // 50 ms después avanza suavemente hacia 0.0
        an.begin(mid + Duration::from_millis(50), true);
        let back = an.value(1u8, 0.0, 100);
        assert!(back > 0.0 && back < at_mid);
        assert!(an.end());
    }

    #[test]
    fn reaches_exact_target_and_stops() {
        let base = Instant::now();
        let mut an = Anims::new();
        an.begin(base, true);
        an.value(1u8, 0.0, MOVE_MS);
        an.end();

        an.begin(base, true);
        an.value(1u8, 1.0, MOVE_MS);
        assert!(an.end());

        an.begin(base + Duration::from_millis(MOVE_MS as u64), true);
        assert_eq!(an.value(1u8, 1.0, MOVE_MS), 1.0);
        assert!(!an.end());

        // ms = 0 no divide por cero y llega de inmediato
        an.begin(base + Duration::from_millis(MOVE_MS as u64 + 10), true);
        assert_eq!(an.value(1u8, 2.0, 0), 2.0);
        assert!(!an.end());
    }

    #[test]
    fn disabled_snaps_immediately() {
        let base = Instant::now();
        let mut an = Anims::new();
        an.begin(base, true);
        an.value(1u8, 0.0, FAST_MS);
        an.end();

        an.begin(base, true);
        an.value(1u8, 1.0, FAST_MS);
        assert!(an.end());

        // Deshabilitado a mitad de vuelo: salta al destino y se detiene
        an.begin(base + Duration::from_millis(30), false);
        assert_eq!(an.value(1u8, 1.0, FAST_MS), 1.0);
        assert!(!an.end());
    }

    #[test]
    fn unseen_keys_dropped_and_return_settled() {
        let base = Instant::now();
        let mut an = Anims::new();
        an.begin(base, true);
        an.value(1u8, 0.0, FAST_MS);
        an.end();

        // Fotograma sin la clave 1: se descarta
        an.begin(base + Duration::from_millis(16), true);
        assert!(!an.end());

        // Reaparece con otro destino: vuelve asentada sin animar
        an.begin(base + Duration::from_millis(32), true);
        assert_eq!(an.value(1u8, 1.0, FAST_MS), 1.0);
        assert!(!an.end());
    }
}
