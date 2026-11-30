//! Petit noyau SIMD sans dépendance externe.
//!
//! Le moteur n'utilise pas `std::simd` (encore instable) et ne dépend d'aucune
//! crate : on appelle directement les intrinsèques `x86_64` avec détection au
//! runtime. Trois chemins sont disponibles, du plus rapide au plus portable :
//!
//! - `AVX-512 VPOPCNTDQ` : 4 × `popcnt` en une instruction (`_mm512_popcnt_epi64`) ;
//! - `AVX2` : comparaison vectorisée (`vpcmpeqq` + `vpmovmskb`) pour tester 4
//!   bitboards à la fois ; une variante `pshufb` + `psadbw` est aussi fournie
//!   et testée, mais plus lente que le SWAR auto-vectorisé sur un lot de 4 mots ;
//! - défaut hors AVX-512 : 4 × `u64::count_ones()`, auto-vectorisé par LLVM en
//!   SWAR SSE2 (`psrlw` / `pand` / `psadbw`), plus rapide que le `pshufb` AVX2
//!   sur un lot de 4 mots ; `POPCNT` matériel reste utilisé pour les popcounts
//!   unitaires dans `bits.rs`.
//!
//! Tout est déterministe : les résultats sont identiques quel que soit le
//! chemin choisi (les tests comparent les trois implémentations). Le back-end
//! est détecté une seule fois via `OnceLock`, donc le coût par appel est
//! minimal même dans l'évaluation, appelée des millions de fois.

use std::sync::OnceLock;

#[cfg(target_arch = "x86_64")]
static AVX2: OnceLock<bool> = OnceLock::new();
#[cfg(target_arch = "x86_64")]
static AVX512_POPCNT: OnceLock<bool> = OnceLock::new();

#[cfg(target_arch = "x86_64")]
#[inline]
fn avx2() -> bool {
    *AVX2.get_or_init(|| std::is_x86_feature_detected!("avx2"))
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn avx512_popcnt() -> bool {
    *AVX512_POPCNT.get_or_init(|| {
        std::is_x86_feature_detected!("avx512f") && std::is_x86_feature_detected!("avx512vpopcntdq")
    })
}

/// Nom du chemin réellement utilisé (`debug on` l'affiche).
pub fn backend() -> &'static str {
    #[cfg(target_arch = "x86_64")]
    {
        if avx512_popcnt() {
            return "avx512vpopcntdq";
        }
        if avx2() {
            return "avx2+swar";
        }
    }
    "swar"
}

/// Population count de 4 mots de 64 bits en parallèle.
#[inline]
pub fn popcount4(values: &[u64; 4]) -> [u32; 4] {
    #[cfg(target_arch = "x86_64")]
    {
        if avx512_popcnt() {
            return unsafe { popcount4_avx512(values) };
        }
        // Sur les CPU seulement AVX2, le popcount « nibble » vectorisé est
        // plus lent que le SWAR auto-vectorisé par LLVM : on garde ce dernier
        // (voir les commentaires de `popcount4_avx2`).
    }
    scalar_popcount4(values)
}

/// Sur x86_64, LLVM auto-vectorise ces 4 `count_ones()` en SWAR SSE2
/// (`psrlw`/`pand`/`psadbw`). Mesuré ici, ce chemin est plus rapide que le
/// `pshufb` AVX2 pour un lot de 4 mots ; il reste donc le défaut hors AVX-512.
#[inline]
fn scalar_popcount4(values: &[u64; 4]) -> [u32; 4] {
    [
        values[0].count_ones(),
        values[1].count_ones(),
        values[2].count_ones(),
        values[3].count_ones(),
    ]
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f,avx512vpopcntdq")]
unsafe fn popcount4_avx512(values: &[u64; 4]) -> [u32; 4] {
    use std::arch::x86_64::{
        _mm512_loadu_si512, _mm512_popcnt_epi64, _mm512_storeu_si512, __m512i,
    };

    let v = _mm512_loadu_si512(values.as_ptr() as *const __m512i);
    let counted = _mm512_popcnt_epi64(v);
    let mut out = [0u64; 4];
    _mm512_storeu_si512(out.as_mut_ptr() as *mut __m512i, counted);
    [
        out[0] as u32,
        out[1] as u32,
        out[2] as u32,
        out[3] as u32,
    ]
}

/// Implémentation AVX2 de référence (popcount par nibbles via `pshufb` +
/// `psadbw`). Elle est testée, mais le dispatch ne la choisit pas : mesurée sur
/// la machine de développement, elle est plus lente que 4 × POPCNT matériel
/// pour un lot de 4 mots. Gardée comme chemin alternatif documenté/testé.
#[cfg(target_arch = "x86_64")]
#[allow(dead_code)]
#[target_feature(enable = "avx2")]
unsafe fn popcount4_avx2(values: &[u64; 4]) -> [u32; 4] {
    use std::arch::x86_64::{
        _mm256_add_epi8, _mm256_and_si256, _mm256_loadu_si256, _mm256_sad_epu8,
        _mm256_set1_epi8, _mm256_setr_epi8, _mm256_setzero_si256, _mm256_shuffle_epi8,
        _mm256_srli_epi16, _mm256_storeu_si256, __m256i,
    };

    // Table de popcount des nibbles (0..15), dupliquée sur les deux demi-registres.
    let lut = _mm256_setr_epi8(
        0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4, 0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2,
        3, 3, 4,
    );
    let v = _mm256_loadu_si256(values.as_ptr() as *const __m256i);
    let mask = _mm256_set1_epi8(0x0f);
    let lo = _mm256_and_si256(v, mask);
    let hi = _mm256_and_si256(_mm256_srli_epi16(v, 4), mask);
    let bytes = _mm256_add_epi8(
        _mm256_shuffle_epi8(lut, lo),
        _mm256_shuffle_epi8(lut, hi),
    );
    // `psadbw` additionne les 8 octets de chaque mot de 64 bits.
    let sums = _mm256_sad_epu8(bytes, _mm256_setzero_si256());
    let mut out = [0u64; 4];
    _mm256_storeu_si256(out.as_mut_ptr() as *mut __m256i, sums);
    [
        out[0] as u32,
        out[1] as u32,
        out[2] as u32,
        out[3] as u32,
    ]
}

/// Masque de bits : le bit `i` est à 1 si `values[i] != 0`.
#[inline]
pub fn any_nonzero4(values: &[u64; 4]) -> u8 {
    #[cfg(target_arch = "x86_64")]
    {
        if avx2() {
            return unsafe { any_nonzero4_avx2(values) };
        }
    }
    let mut mask = 0u8;
    for (i, &v) in values.iter().enumerate() {
        if v != 0 {
            mask |= 1 << i;
        }
    }
    mask
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn any_nonzero4_avx2(values: &[u64; 4]) -> u8 {
    use std::arch::x86_64::{
        _mm256_cmpeq_epi64, _mm256_loadu_si256, _mm256_movemask_epi8, _mm256_setzero_si256,
        __m256i,
    };

    let v = _mm256_loadu_si256(values.as_ptr() as *const __m256i);
    let zero = _mm256_movemask_epi8(_mm256_cmpeq_epi64(v, _mm256_setzero_si256())) as u32;
    let mut mask = 0u8;
    for lane in 0..4 {
        // Une lane nulle donne 0xFF sur ses 8 octets dans le masque.
        if (zero >> (lane * 8)) & 0xff != 0xff {
            mask |= 1 << lane;
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(state: &mut u64) -> u64 {
        *state = state
            .wrapping_add(0x9E37_79B9_7F4A_7C15)
            .wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[test]
    fn popcount4_matches_scalar_for_random_words() {
        let mut state = 0x1234_5678_9ABC_DEF0u64;
        for _ in 0..20_000 {
            let values = [rng(&mut state), rng(&mut state), rng(&mut state), rng(&mut state)];
            assert_eq!(popcount4(&values), scalar_popcount4(&values));
            // Vérifie aussi l'implémentation AVX2 explicitement quand elle existe.
            #[cfg(target_arch = "x86_64")]
            if std::is_x86_feature_detected!("avx2") {
                assert_eq!(unsafe { popcount4_avx2(&values) }, scalar_popcount4(&values));
            }
        }
    }

    #[test]
    fn any_nonzero4_matches_scalar() {
        let mut state = 0xDEAD_BEEF_CAFE_1234u64;
        for _ in 0..5_000 {
            let values = [
                rng(&mut state) & rng(&mut state),
                rng(&mut state) & rng(&mut state),
                rng(&mut state) & rng(&mut state),
                rng(&mut state) & rng(&mut state),
            ];
            let expected = {
                let mut m = 0u8;
                for (i, &v) in values.iter().enumerate() {
                    if v != 0 {
                        m |= 1 << i;
                    }
                }
                m
            };
            assert_eq!(any_nonzero4(&values), expected);
            #[cfg(target_arch = "x86_64")]
            if std::is_x86_feature_detected!("avx2") {
                assert_eq!(unsafe { any_nonzero4_avx2(&values) }, expected);
            }
        }
    }

    #[test]
    fn backend_is_reported() {
        assert!(!backend().is_empty());
    }
}
