use crate::models::*;
use std::collections::{HashMap, HashSet};

pub struct AffinityCalculator<'a> {
    master: &'a MasterData,
    pair_cache: HashMap<i64, i32>,
    triple_cache: HashMap<i64, i32>,
    all_chara_ids: Vec<i32>,
}

impl<'a> AffinityCalculator<'a> {
    pub fn new(master: &'a MasterData) -> Self {
        let mut all_chara_ids: Vec<i32> = master
            .chara_names
            .keys()
            .copied()
            .filter(|&cid| (1000..2000).contains(&cid))
            .collect();
        if all_chara_ids.is_empty() {
            for c in master.cards.values() {
                if !all_chara_ids.contains(&c.chara_id) {
                    all_chara_ids.push(c.chara_id);
                }
            }
        }
        Self {
            master,
            pair_cache: HashMap::new(),
            triple_cache: HashMap::new(),
            all_chara_ids,
        }
    }

    pub fn pair_affinity(&mut self, c1: i32, c2: i32) -> i32 {
        if c1 <= 0 || c2 <= 0 || c1 == c2 {
            return 0;
        }
        let (a, b) = if c1 < c2 { (c1, c2) } else { (c2, c1) };
        let key = ((a as i64) << 20) | ((b as u32) as i64);
        if let Some(&cached) = self.pair_cache.get(&key) {
            return cached;
        }
        let (Some(r1), Some(r2)) = (
            self.master.chara_relation_types.get(&a),
            self.master.chara_relation_types.get(&b),
        ) else {
            self.pair_cache.insert(key, 0);
            return 0;
        };
        let set1: HashSet<i32> = r1.iter().copied().collect();
        let mut sum = 0;
        for &rt in r2 {
            if set1.contains(&rt) {
                if let Some(&pts) = self.master.relation_points.get(&rt) {
                    sum += pts;
                }
            }
        }
        self.pair_cache.insert(key, sum);
        sum
    }

    pub fn triple_affinity(&mut self, c1: i32, c2: i32, c3: i32) -> i32 {
        if c1 <= 0 || c2 <= 0 || c3 <= 0 || c1 == c2 || c1 == c3 || c2 == c3 {
            return 0;
        }
        let mut arr = [c1, c2, c3];
        arr.sort_unstable();
        let [x, y, z] = arr;
        let key = ((x as i64) << 40) | (((y as u32) as i64) << 20) | ((z as u32) as i64);
        if let Some(&cached) = self.triple_cache.get(&key) {
            return cached;
        }
        let (Some(r1), Some(r2), Some(r3)) = (
            self.master.chara_relation_types.get(&x),
            self.master.chara_relation_types.get(&y),
            self.master.chara_relation_types.get(&z),
        ) else {
            self.triple_cache.insert(key, 0);
            return 0;
        };
        let s1: HashSet<i32> = r1.iter().copied().collect();
        let s2: HashSet<i32> = r2.iter().copied().collect();
        let mut sum = 0;
        for &rt in r3 {
            if s1.contains(&rt) && s2.contains(&rt) {
                if let Some(&pts) = self.master.relation_points.get(&rt) {
                    sum += pts;
                }
            }
        }
        self.triple_cache.insert(key, sum);
        sum
    }

    pub fn compute_single_branch_affinity(&mut self, trainee_chara_id: i32, p1: &TrainedChara) -> i32 {
        if trainee_chara_id <= 0 || p1.chara_id == trainee_chara_id {
            return 0;
        }
        let mut score = self.pair_affinity(trainee_chara_id, p1.chara_id);
        for gp in p1.grandparents.iter().take(2) {
            score += self.triple_affinity(trainee_chara_id, p1.chara_id, gp.chara_id);
            score += shared_saddle_bonus(&p1.win_saddles, &gp.win_saddles);
        }
        score
    }

    pub fn compute_full_lineage_affinity(
        &mut self,
        trainee_chara_id: i32,
        p1: Option<&TrainedChara>,
        p2: Option<&UmaMoeCandidate>,
    ) -> i32 {
        let mut score = 0;
        let p1_chara = p1.map(|x| x.chara_id).unwrap_or(0);
        let p2_chara = p2.map(|x| x.main_chara_id).unwrap_or(0);
        if let Some(v1) = p1 {
            score += self.compute_single_branch_affinity(trainee_chara_id, v1);
        }
        if let Some(c2) = p2 {
            if p2_chara > 0 && p2_chara != trainee_chara_id {
                score += self.pair_affinity(trainee_chara_id, p2_chara);
                if c2.left_chara_id > 0 {
                    score += self.triple_affinity(trainee_chara_id, p2_chara, c2.left_chara_id);
                }
                if c2.right_chara_id > 0 {
                    score += self.triple_affinity(trainee_chara_id, p2_chara, c2.right_chara_id);
                }
                if !c2.main_win_saddles.is_empty() {
                    score += shared_saddle_bonus(&c2.main_win_saddles, &c2.left_win_saddles);
                    score += shared_saddle_bonus(&c2.main_win_saddles, &c2.right_win_saddles);
                } else if c2.win_count > 0 {
                    score += (c2.win_count * 3).min(36);
                }
            }
        }
        if let (Some(v1), Some(c2)) = (p1, p2) {
            if p1_chara > 0 && p2_chara > 0 && p1_chara != p2_chara {
                score += self.pair_affinity(p1_chara, p2_chara);
                if !c2.main_win_saddles.is_empty() {
                    score += shared_saddle_bonus(&v1.win_saddles, &c2.main_win_saddles);
                } else if !v1.win_saddles.is_empty() && c2.win_count > 0 {
                    let m = (v1.win_saddles.len() as i32).min(c2.win_count);
                    score += ((m as f64 * 1.5).round() as i32).min(18);
                }
            }
        }
        score
    }

    pub fn get_top_affinity_charas(&mut self, trainee_chara_id: i32, parent1_chara_id: i32, top_n: usize) -> Vec<i32> {
        let ids = self.all_chara_ids.clone();
        let mut ranked: Vec<(i32, i32)> = Vec::new();
        for cid in ids {
            if cid == trainee_chara_id || cid == parent1_chara_id {
                continue;
            }
            let s = self.pair_affinity(trainee_chara_id, cid) + self.pair_affinity(parent1_chara_id, cid);
            if s > 0 {
                ranked.push((cid, s));
            }
        }
        ranked.sort_by(|a, b| b.1.cmp(&a.1));
        ranked.into_iter().take(top_n).map(|x| x.0).collect()
    }
}

pub fn affinity_badge(score: i32) -> &'static str {
    if score >= 151 {
        "◎"
    } else if score >= 51 {
        "○"
    } else {
        "△"
    }
}

fn shared_saddle_bonus(a: &[i32], b: &[i32]) -> i32 {
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let set: HashSet<i32> = a.iter().copied().collect();
    let shared = b.iter().filter(|id| set.contains(id)).count() as i32;
    shared * 3
}
