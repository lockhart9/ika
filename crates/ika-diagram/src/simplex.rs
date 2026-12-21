//! ネットワーク単体法。`x[to] - x[from] >= len` をすべて満たし、`w * (x[to] - x[from])` の合計が
//! 最小になる整数の `x` を求める。図の段（どの箱を上に置くか）と横の位置の両方をこれで決める
//! （Gansner ほか「A Technique for Drawing Directed Graphs」の方法）。

#[derive(Debug, Clone, Copy)]
pub(crate) struct Arc {
    pub from: usize,
    pub to: usize,
    pub len: i32,
    pub w: i32,
}

/// 根から見た、木の親と、部分木の範囲（行きがけ順の番号）
struct Rooted {
    /// 親につながる辺の番号。根は `None`
    up: Vec<Option<usize>>,
    order: Vec<usize>,
    enter: Vec<usize>,
    leave: Vec<usize>,
}

/// `arcs` が有向の閉路を持つときは、閉路の制約を満たさない位置を返す（止まらずに終わる）
pub(crate) fn solve(n: usize, arcs: &[Arc]) -> Vec<i32> {
    if n == 0 {
        return Vec::new();
    }
    // つながっていない部分は、仮の点 n から重さ 0 の辺でつなぐ
    let mut arcs = arcs.to_vec();
    for v in first_of_components(n, &arcs) {
        arcs.push(Arc {
            from: n,
            to: v,
            len: 0,
            w: 0,
        });
    }
    let total = n + 1;
    let Some(mut x) = longest_path(total, &arcs) else {
        return vec![0; n];
    };
    let mut tree = tight_tree(total, &arcs, &mut x);
    let mut balance = vec![0i64; total];
    for a in &arcs {
        balance[a.from] += i64::from(a.w);
        balance[a.to] -= i64::from(a.w);
    }
    let mut start = 0;
    for _ in 0..(total * 8 + 200) {
        let rooted = root(total, &arcs, &tree);
        // 部分木から出る重さと入る重さの差
        let mut net = balance.clone();
        for &v in rooted.order.iter().rev() {
            if let Some(e) = rooted.up[v] {
                let parent = arcs[e].from + arcs[e].to - v;
                net[parent] += net[v];
            }
        }
        // 外すと合計が減る木の辺を、前回の続きから探す（同じ辺を行き来しないように）
        let found = (0..total).map(|i| (start + i) % total).find(|&v| {
            rooted.up[v].is_some_and(|e| {
                if arcs[e].to == v {
                    net[v] > 0
                } else {
                    net[v] < 0
                }
            })
        });
        let Some(v) = found else { break };
        start = v + 1;
        let leaving = rooted.up[v].expect("found");
        let inside =
            |u: usize| rooted.enter[v] <= rooted.enter[u] && rooted.enter[u] < rooted.leave[v];
        let rising = arcs[leaving].to == v;
        let entering = arcs
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                if rising {
                    inside(a.from) && !inside(a.to)
                } else {
                    inside(a.to) && !inside(a.from)
                }
            })
            .min_by_key(|(_, a)| slack(a, &x))
            .map(|(i, a)| (i, slack(a, &x)));
        let Some((entering, by)) = entering else {
            break;
        };
        for (u, at) in x.iter_mut().enumerate().take(total) {
            if inside(u) {
                *at += if rising { by } else { -by };
            }
        }
        let at = tree.iter().position(|&e| e == leaving).expect("木の辺");
        tree[at] = entering;
    }
    let least = x[..n].iter().copied().min().unwrap_or(0);
    x[..n].iter().map(|v| v - least).collect()
}

/// 制約に閉路がないか（あると、すべてを満たす位置がない）
pub(crate) fn is_acyclic(n: usize, arcs: &[Arc]) -> bool {
    longest_path(n, arcs).is_some()
}

fn slack(a: &Arc, x: &[i32]) -> i32 {
    x[a.to] - x[a.from] - a.len
}

fn first_of_components(n: usize, arcs: &[Arc]) -> Vec<usize> {
    let mut near = vec![Vec::new(); n];
    for a in arcs {
        near[a.from].push(a.to);
        near[a.to].push(a.from);
    }
    let mut seen = vec![false; n];
    let mut firsts = Vec::new();
    for v in 0..n {
        if seen[v] {
            continue;
        }
        firsts.push(v);
        seen[v] = true;
        let mut stack = vec![v];
        while let Some(u) = stack.pop() {
            for &t in &near[u] {
                if !seen[t] {
                    seen[t] = true;
                    stack.push(t);
                }
            }
        }
    }
    firsts
}

/// すべての制約を満たす最初の位置。閉路があれば `None`
fn longest_path(n: usize, arcs: &[Arc]) -> Option<Vec<i32>> {
    let mut waiting = vec![0; n];
    let mut out = vec![Vec::new(); n];
    for (i, a) in arcs.iter().enumerate() {
        waiting[a.to] += 1;
        out[a.from].push(i);
    }
    let mut x = vec![0; n];
    let mut ready: Vec<usize> = (0..n).filter(|&v| waiting[v] == 0).collect();
    let mut done = 0;
    while let Some(v) = ready.pop() {
        done += 1;
        for &e in &out[v] {
            let a = &arcs[e];
            x[a.to] = x[a.to].max(x[v] + a.len);
            waiting[a.to] -= 1;
            if waiting[a.to] == 0 {
                ready.push(a.to);
            }
        }
    }
    (done == n).then_some(x)
}

/// ゆるみのない辺だけの全域木を作る。足りなければ木ごと寄せる
fn tight_tree(n: usize, arcs: &[Arc], x: &mut [i32]) -> Vec<usize> {
    let mut inside = vec![false; n];
    inside[0] = true;
    let mut tree = Vec::new();
    while tree.len() + 1 < n {
        let nearest = arcs
            .iter()
            .enumerate()
            .filter(|(_, a)| inside[a.from] != inside[a.to])
            .min_by_key(|(_, a)| slack(a, x));
        let Some((e, a)) = nearest else { break };
        let by = slack(a, x);
        if by != 0 {
            let by = if inside[a.from] { by } else { -by };
            for v in 0..n {
                if inside[v] {
                    x[v] += by;
                }
            }
        }
        inside[a.from] = true;
        inside[a.to] = true;
        tree.push(e);
    }
    tree
}

fn root(n: usize, arcs: &[Arc], tree: &[usize]) -> Rooted {
    let mut near = vec![Vec::new(); n];
    for &e in tree {
        near[arcs[e].from].push(e);
        near[arcs[e].to].push(e);
    }
    let mut rooted = Rooted {
        up: vec![None; n],
        order: Vec::with_capacity(n),
        enter: vec![0; n],
        leave: vec![0; n],
    };
    let mut stack = vec![(0, false)];
    while let Some((v, closing)) = stack.pop() {
        if closing {
            rooted.leave[v] = rooted.order.len();
            continue;
        }
        rooted.enter[v] = rooted.order.len();
        rooted.order.push(v);
        stack.push((v, true));
        for &e in &near[v] {
            if rooted.up[v] == Some(e) {
                continue;
            }
            let child = arcs[e].from + arcs[e].to - v;
            rooted.up[child] = Some(e);
            stack.push((child, false));
        }
    }
    rooted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arc(from: usize, to: usize, len: i32, w: i32) -> Arc {
        Arc { from, to, len, w }
    }

    fn cost(x: &[i32], arcs: &[Arc]) -> i32 {
        arcs.iter().map(|a| a.w * (x[a.to] - x[a.from])).sum()
    }

    #[test]
    fn ranks_a_chain_with_a_shortcut() {
        let arcs = [arc(0, 1, 1, 1), arc(1, 2, 1, 1), arc(0, 2, 1, 1)];
        assert_eq!(solve(3, &arcs), [0, 1, 2]);
    }

    #[test]
    fn pulls_a_loose_node_towards_its_only_neighbour() {
        // 3 は 2 だけにつながるので、最長路（0 段目）ではなく 1 段目に寄る
        let arcs = [arc(0, 1, 1, 1), arc(1, 2, 1, 1), arc(3, 2, 1, 1)];
        assert_eq!(solve(4, &arcs), [0, 1, 2, 1]);
    }

    #[test]
    fn matches_brute_force_on_small_graphs() {
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) % n
        };
        for _ in 0..200 {
            let mut arcs = Vec::new();
            for to in 1..5usize {
                arcs.push(arc(next(to as u32) as usize, to, 1, 1 + next(3) as i32));
                let from = next(to as u32) as usize;
                arcs.push(arc(from, to, next(3) as i32, next(4) as i32));
            }
            let x = solve(5, &arcs);
            assert!(arcs.iter().all(|a| slack(a, &x) >= 0), "{arcs:?} {x:?}");
            let mut best = i32::MAX;
            for code in 0..9i32.pow(4) {
                let y = [0, code % 9, code / 9 % 9, code / 81 % 9, code / 729];
                if arcs.iter().all(|a| slack(a, &y) >= 0) {
                    best = best.min(cost(&y, &arcs));
                }
            }
            assert_eq!(cost(&x, &arcs), best, "{arcs:?} {x:?}");
        }
    }

    #[test]
    fn separate_parts_and_cycles_do_not_hang() {
        assert_eq!(solve(2, &[]), [0, 0]);
        assert_eq!(solve(2, &[arc(0, 1, 1, 1), arc(1, 0, 1, 1)]), [0, 0]);
        assert!(solve(0, &[]).is_empty());
    }
}
