//! Moments as plain seconds, with no clock read: tests and rules with a date stay deterministic.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ravenrs_core::civil;

/// A moment, in seconds since 1970-01-01 UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instante(pub i64);

/// Days since 1970-01-01 of a civil date, `None` for one the calendar does not have.
fn dias_de(ano: i64, mes: i64, dia: i64) -> Option<i64> {
    civil::days_from_civil(ano, u32::try_from(mes).ok()?, u32::try_from(dia).ok()?)
}

/// The civil date of a number of days since 1970-01-01.
fn data_de(dias: i64) -> (i64, i64, i64) {
    let (ano, mes, dia) = civil::civil_from_days(dias);
    (ano, i64::from(mes), i64::from(dia))
}

fn numero(texto: &str, inicio: usize, fim: usize) -> Option<i64> {
    let parte = texto.get(inicio..fim)?;
    if parte.bytes().all(|b| b.is_ascii_digit()) { parte.parse().ok() } else { None }
}

impl Instante {
    /// A moment from date and time in UTC. A month out of 1–12 or a day the month does not have
    /// is taken as the nearest real one (February 30 is February 28 or 29); what comes from outside
    /// is read by [`Instante::de_xml`], which refuses it instead.
    #[must_use]
    pub fn utc(ano: i64, mes: i64, dia: i64, hora: i64, minuto: i64, segundo: i64) -> Self {
        let mes = mes.clamp(1, 12);
        let dia = dia.clamp(1, i64::from(civil::days_in_month(ano, mes as u32)));
        Self(dias_de(ano, mes, dia).unwrap_or(0) * 86_400 + hora * 3600 + minuto * 60 + segundo)
    }

    /// A moment from date and time in UTC as a file or certificate gives it: `None` for a date the
    /// calendar does not have or a time past 23:59:59.
    pub(crate) fn utc_lido(
        ano: i64,
        mes: i64,
        dia: i64,
        hora: i64,
        minuto: i64,
        segundo: i64,
    ) -> Option<Self> {
        if !(0..24).contains(&hora) || !(0..60).contains(&minuto) || !(0..60).contains(&segundo) {
            return None;
        }
        Some(Self(dias_de(ano, mes, dia)? * 86_400 + hora * 3600 + minuto * 60 + segundo))
    }

    /// Reads `2026-11-05T14:30:00-03:00`, the form of the layout.
    #[must_use]
    pub fn de_xml(texto: &str) -> Option<Self> {
        if texto.len() != 25 {
            return None;
        }
        let base = Self::utc_lido(
            numero(texto, 0, 4)?,
            numero(texto, 5, 7)?,
            numero(texto, 8, 10)?,
            numero(texto, 11, 13)?,
            numero(texto, 14, 16)?,
            numero(texto, 17, 19)?,
        )?;
        let fuso = numero(texto, 20, 22)? * 3600 + numero(texto, 23, 25)? * 60;
        match texto.as_bytes().get(19) {
            Some(b'-') => Some(Self(base.0 + fuso)),
            Some(b'+') => Some(Self(base.0 - fuso)),
            _ => None,
        }
    }

    /// Writes the moment in the form of the layout, in the -03:00 offset.
    #[must_use]
    pub fn para_xml(self) -> String {
        let local = self.0 - 3 * 3600;
        let (ano, mes, dia) = data_de(local.div_euclid(86_400));
        let resto = local.rem_euclid(86_400);
        format!(
            "{ano:04}-{mes:02}-{dia:02}T{:02}:{:02}:{:02}-03:00",
            resto / 3600,
            (resto % 3600) / 60,
            resto % 60
        )
    }

    /// The moment some time after this one.
    #[must_use]
    pub fn depois(self, tempo: Duration) -> Self {
        Self(self.0.saturating_add(i64::try_from(tempo.as_secs()).unwrap_or(i64::MAX)))
    }

    /// Date and time in UTC, as the parts an X.509 time needs.
    pub(crate) fn partes_utc(self) -> (i64, i64, i64, i64, i64, i64) {
        let (ano, mes, dia) = data_de(self.0.div_euclid(86_400));
        let resto = self.0.rem_euclid(86_400);
        (ano, mes, dia, resto / 3600, (resto % 3600) / 60, resto % 60)
    }
}

/// A clock that only moves when told to, for rules with a date and for injected latency.
#[derive(Clone, Debug)]
pub struct RelogioControlado(Arc<Mutex<Instante>>);

impl RelogioControlado {
    /// A clock standing at this moment.
    #[must_use]
    pub fn em(instante: Instante) -> Self {
        Self(Arc::new(Mutex::new(instante)))
    }

    /// The current moment.
    #[must_use]
    pub fn agora(&self) -> Instante {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves the clock forward.
    pub fn avancar(&self, tempo: Duration) {
        let mut agora = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *agora = agora.depois(tempo);
    }

    /// Puts the clock at this moment, even backward.
    pub fn ir_para(&self, instante: Instante) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = instante;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_form_goes_there_and_back() {
        let texto = "2026-11-05T14:30:00-03:00";
        let instante = Instante::de_xml(texto).expect("moment");
        assert_eq!(instante.para_xml(), texto);
        assert_eq!(Instante::de_xml("2026-11-05T17:30:00+00:00"), Some(instante));
        assert_eq!(instante, Instante::utc(2026, 11, 5, 17, 30, 0));
    }

    #[test]
    fn known_epochs_and_leap_days() {
        assert_eq!(Instante::utc(1970, 1, 1, 0, 0, 0).0, 0);
        assert_eq!(Instante::utc(2000, 3, 1, 0, 0, 0).0, 951_868_800);
        assert_eq!(Instante::utc(2028, 2, 29, 12, 0, 0).partes_utc(), (2028, 2, 29, 12, 0, 0));
    }

    #[test]
    fn bad_text_is_refused() {
        assert_eq!(Instante::de_xml("ontem"), None);
        assert_eq!(Instante::de_xml("2026-11-05T14:30:00Z"), None);
    }

    #[test]
    fn an_impossible_moment_read_from_outside_is_refused() {
        for texto in [
            "2026-02-29T10:00:00-03:00",
            "2026-13-01T10:00:00-03:00",
            "2026-04-31T10:00:00-03:00",
            "2026-00-10T10:00:00-03:00",
            "2026-11-05T24:00:00-03:00",
            "2026-11-05T14:60:00-03:00",
            "2026-11-05T14:30:60-03:00",
        ] {
            assert_eq!(Instante::de_xml(texto), None, "{texto}");
        }
        assert!(Instante::de_xml("2028-02-29T23:59:59-03:00").is_some());
    }

    #[test]
    fn an_impossible_date_in_code_is_the_nearest_real_one() {
        assert_eq!(Instante::utc(2026, 2, 30, 0, 0, 0), Instante::utc(2026, 2, 28, 0, 0, 0));
        assert_eq!(Instante::utc(2028, 2, 31, 0, 0, 0), Instante::utc(2028, 2, 29, 0, 0, 0));
        assert_eq!(Instante::utc(2026, 13, 1, 0, 0, 0), Instante::utc(2026, 12, 1, 0, 0, 0));
        assert_eq!(Instante::utc(2026, 1, 0, 0, 0, 0), Instante::utc(2026, 1, 1, 0, 0, 0));
    }

    #[test]
    fn clock_only_moves_when_told() {
        let relogio = RelogioControlado::em(Instante(100));
        relogio.avancar(Duration::from_secs(5));
        assert_eq!(relogio.agora(), Instante(105));
        relogio.ir_para(Instante(1));
        assert_eq!(relogio.agora(), Instante(1));
    }
}
