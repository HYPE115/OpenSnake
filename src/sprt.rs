//! SPRT — Sequential Probability Ratio Test.
//!
//! Test statistique séquentiel pour comparer la force de deux moteurs (ou deux
//! versions d'un même moteur) en jouant des parties. Le SPRT calcule un
//! rapport de vraisemblance (likelihood ratio, LR) à chaque nouvelle partie et
//! s'arrête quand on peut conclure, avec des risques d'erreur donnés (alpha,
//! beta), que :
//!   - H0 est vrai  : le nouveau moteur n'est pas meilleur (diff Elo <= elo0)
//!   - H1 est vrai  : le nouveau moteur est meilleur (diff Elo >= elo1)
//!   - ou continuer à jouer (LR entre les deux bornes).
//!
//! Ce module est purement statistique et ne dépend d'aucune crate externe. Il
//! ne joue pas de parties : il accumule les résultats (W/D/L) fournis
//! extérieurement et expose la décision SPRT.
//!
//! Référence : la même approche que celle utilisée par `fishtest` / `cutechess`
//! (modèle Elo, score = 1/(1+10^(-elo/400))).



/// Résultat d'une partie du point de vue du moteur testé (le "nouveau").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameResult {
    Win,   // +1 point
    Draw,  // +0.5 point
    Loss,  // +0 point
}

impl GameResult {
    pub fn score(self) -> f64 {
        match self {
            GameResult::Win => 1.0,
            GameResult::Draw => 0.5,
            GameResult::Loss => 0.0,
        }
    }
}

/// Modèle statistique du SPRT.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SprtModel {
    /// Modèle Elo : score attendu = 1 / (1 + 10^(-elo/400)).
    Elo,
}

/// Décision du SPRT après une partie.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SprtDecision {
    /// Accepter H0 : le nouveau moteur n'est pas meilleur (diff <= elo0).
    AcceptH0,
    /// Accepter H1 : le nouveau moteur est meilleur (diff >= elo1).
    AcceptH1,
    /// Continuer à jouer : le LR est entre les deux bornes.
    Continue,
}

/// Paramètres du SPRT.
#[derive(Clone, Copy, Debug)]
pub struct SprtParams {
    /// Différence de Elo sous H0 (ex: -5.0 => nouveau moteur 5 elo plus faible).
    pub elo0: f64,
    /// Différence de Elo sous H1 (ex:  5.0 => nouveau moteur 5 elo plus fort).
    pub elo1: f64,
    /// Risque d'erreur type I (conclure H1 alors que H0, ex: 0.05).
    pub alpha: f64,
    /// Risque d'erreur type II (conclure H0 alors que H1, ex: 0.10).
    pub beta: f64,
    /// Modèle statistique utilisé.
    pub model: SprtModel,
}

impl Default for SprtParams {
    fn default() -> Self {
        SprtParams {
            elo0: -5.0,
            elo1: 5.0,
            alpha: 0.05,
            beta: 0.10,
            model: SprtModel::Elo,
        }
    }
}

impl SprtParams {
    /// Score attendu du nouveau moteur sous une hypothèse donnée.
    fn expected_score(&self, elo_diff: f64) -> f64 {
        1.0 / (1.0 + 10.0f64.powf(-elo_diff / 400.0))
    }

    /// Borne inférieure du LR : accepter H0 si lr <= lower.
    pub fn lower_bound(&self) -> f64 {
        self.beta / (1.0 - self.alpha)
    }

    /// Borne supérieure du LR : accepter H1 si lr >= upper.
    pub fn upper_bound(&self) -> f64 {
        (1.0 - self.beta) / self.alpha
    }

    /// Borne inférieure en log-LR.
    pub fn log_lower(&self) -> f64 {
        self.lower_bound().ln()
    }

    /// Borne supérieure en log-LR.
    pub fn log_upper(&self) -> f64 {
        self.upper_bound().ln()
    }
}

/// État du SPRT : accumulateur de parties et rapport de vraisemblance courant.
#[derive(Clone, Debug)]
pub struct SprtState {
    pub params: SprtParams,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    /// Rapport de vraisemblance cumulé (>= 0).
    pub lr: f64,
    /// log(LR) pour les comparaisons (évite les sous/débordements).
    log_lr: f64,
    p0: f64,
    p1: f64,
    q0: f64,
    q1: f64,
}

impl Default for SprtState {
    fn default() -> Self {
        Self::new(SprtParams::default())
    }
}

impl SprtState {
    /// Crée un nouvel état SPRT avec les paramètres donnés.
    pub fn new(params: SprtParams) -> Self {
        let p0 = params.expected_score(params.elo0);
        let p1 = params.expected_score(params.elo1);
        let q0 = 1.0 - p0;
        let q1 = 1.0 - p1;
        SprtState {
            params,
            wins: 0,
            draws: 0,
            losses: 0,
            lr: 1.0,
            log_lr: 0.0,
            p0,
            p1,
            q0,
            q1,
        }
    }

    /// Nombre total de parties jouées.
    pub fn games(&self) -> u32 {
        self.wins + self.draws + self.losses
    }

    /// Score courant du nouveau moteur (victoire + 0.5 * nulle) / parties.
    pub fn score(&self) -> f64 {
        let games = self.games() as f64;
        if games == 0.0 {
            return 0.5;
        }
        (self.wins as f64 + 0.5 * self.draws as f64) / games
    }

    /// Ajoute le résultat d'une partie et met à jour le LR.
    pub fn add_result(&mut self, result: GameResult) {
        match result {
            GameResult::Win => {
                self.wins += 1;
                self.log_lr += (self.p1 / self.p0).ln();
            }
            GameResult::Draw => {
                self.draws += 1;
                // Pour une nulle, on utilise la vraisemblance d'un score de 0.5 :
                // p^0.5 * (1-p)^0.5. Le rapport de vraisemblance est donc
                // sqrt(p1*q1 / (p0*q0)).
                self.log_lr += 0.5 * ((self.p1 * self.q1) / (self.p0 * self.q0)).ln();
            }
            GameResult::Loss => {
                self.losses += 1;
                self.log_lr += (self.q1 / self.q0).ln();
            }
        }
        self.lr = self.log_lr.exp();
    }

    /// Décision courante du SPRT.
    pub fn decision(&self) -> SprtDecision {
        if self.log_lr <= self.params.log_lower() {
            SprtDecision::AcceptH0
        } else if self.log_lr >= self.params.log_upper() {
            SprtDecision::AcceptH1
        } else {
            SprtDecision::Continue
        }
    }

    /// Log-LR courant.
    pub fn log_lr(&self) -> f64 {
        self.log_lr
    }

    /// LR courant.
    pub fn likelihood_ratio(&self) -> f64 {
        self.lr
    }

    /// Remet l'état à zéro (garde les paramètres).
    pub fn reset(&mut self) {
        self.wins = 0;
        self.draws = 0;
        self.losses = 0;
        self.lr = 1.0;
        self.log_lr = 0.0;
    }

    /// Met à jour les bornes Elo et les risques d'erreur, puis recalcule les
    /// probabilités attendues (sans effacer les parties déjà enregistrées).
    pub fn update_params(&mut self, elo0: f64, elo1: f64, alpha: f64, beta: f64) {
        self.params.elo0 = elo0.clamp(-9999.0, 9999.0);
        self.params.elo1 = elo1.clamp(-9999.0, 9999.0);
        self.params.alpha = alpha.clamp(0.0001, 0.9999);
        self.params.beta = beta.clamp(0.0001, 0.9999);
        self.p0 = self.params.expected_score(self.params.elo0);
        self.p1 = self.params.expected_score(self.params.elo1);
        self.q0 = 1.0 - self.p0;
        self.q1 = 1.0 - self.p1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprt_default_params() {
        let p = SprtParams::default();
        assert!((p.elo0 - (-5.0)).abs() < 1e-9);
        assert!((p.elo1 - 5.0).abs() < 1e-9);
        assert!((p.alpha - 0.05).abs() < 1e-9);
        assert!((p.beta - 0.10).abs() < 1e-9);
    }

    #[test]
    fn sprt_expected_score() {
        let p = SprtParams::default();
        // elo diff 0 => score 0.5
        assert!((p.expected_score(0.0) - 0.5).abs() < 1e-12);
        // elo diff positif => score > 0.5
        assert!(p.expected_score(100.0) > 0.5);
        // elo diff négatif => score < 0.5
        assert!(p.expected_score(-100.0) < 0.5);
    }

    #[test]
    fn sprt_bounds() {
        let p = SprtParams::default();
        // lower = beta / (1-alpha) = 0.10/0.95 ≈ 0.1053
        assert!((p.lower_bound() - 0.10 / 0.95).abs() < 1e-12);
        // upper = (1-beta) / alpha = 0.90/0.05 = 18.0
        assert!((p.upper_bound() - 18.0).abs() < 1e-12);
        assert!(p.log_lower() < 0.0);
        assert!(p.log_upper() > 0.0);
    }

    #[test]
    fn sprt_empty_state_is_continue() {
        let s = SprtState::new(SprtParams::default());
        assert_eq!(s.decision(), SprtDecision::Continue);
        assert_eq!(s.games(), 0);
        assert!((s.score() - 0.5).abs() < 1e-12);
    }

    #[test]
    fn sprt_many_wins_accepts_h1() {
        let mut p = SprtParams::default();
        p.elo0 = 0.0;
        p.elo1 = 20.0;
        p.alpha = 0.05;
        p.beta = 0.10;
        let mut s = SprtState::new(p);
        // Beaucoup de victoires d'affilée devraient finir par accepter H1.
        for _ in 0..200 {
            s.add_result(GameResult::Win);
            if s.decision() == SprtDecision::AcceptH1 {
                break;
            }
        }
        assert_eq!(s.decision(), SprtDecision::AcceptH1);
        assert!(s.games() > 0);
    }

    #[test]
    fn sprt_many_losses_accepts_h0() {
        let mut p = SprtParams::default();
        p.elo0 = -20.0;
        p.elo1 = 0.0;
        p.alpha = 0.05;
        p.beta = 0.10;
        let mut s = SprtState::new(p);
        for _ in 0..200 {
            s.add_result(GameResult::Loss);
            if s.decision() == SprtDecision::AcceptH0 {
                break;
            }
        }
        assert_eq!(s.decision(), SprtDecision::AcceptH0);
    }

    #[test]
    fn sprt_draws_move_lr_toward_middle() {
        let p = SprtParams::default();
        let s = SprtState::new(p);
        let log_lr_after_win = {
            let mut tmp = s.clone();
            tmp.add_result(GameResult::Win);
            tmp.log_lr
        };
        let log_lr_after_draw = {
            let mut tmp = s.clone();
            tmp.add_result(GameResult::Draw);
            tmp.log_lr
        };
        let log_lr_after_loss = {
            let mut tmp = s;
            tmp.add_result(GameResult::Loss);
            tmp.log_lr
        };
        // Une nulle doit apporter moins d'information qu'une victoire nette.
        assert!(log_lr_after_draw.abs() < log_lr_after_win.abs());
        // Victoire positive, défaite négative.
        assert!(log_lr_after_win > 0.0);
        assert!(log_lr_after_loss < 0.0);
    }

    #[test]
    fn sprt_reset_clears_results() {
        let mut p = SprtParams::default();
        p.elo0 = -10.0;
        p.elo1 = 10.0;
        let mut s = SprtState::new(p);
        s.add_result(GameResult::Win);
        s.add_result(GameResult::Loss);
        assert_eq!(s.games(), 2);
        s.reset();
        assert_eq!(s.games(), 0);
        assert!((s.lr - 1.0).abs() < 1e-12);
        assert!((s.log_lr - 0.0).abs() < 1e-12);
        assert_eq!(s.decision(), SprtDecision::Continue);
    }

    #[test]
    fn sprt_elo0_stronger_than_elo1_is_invalid() {
        // elo0 >= elo1 n'a pas de sens : H0 dit "mieux ou égal" et H1 dit "mieux".
        // Le SPRT ne devrait pas conclure rapidement dans ce cas.
        let mut p = SprtParams::default();
        p.elo0 = 10.0;
        p.elo1 = 5.0;
        let s = SprtState::new(p);
        // Même avec beaucoup de nulles, ne devrait pas accepter H1 immédiatement.
        assert_eq!(s.decision(), SprtDecision::Continue);
    }
}
