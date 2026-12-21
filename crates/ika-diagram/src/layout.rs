//! 箱と線の自動配置。箱の大きさと線のつながりから、重ならない位置と、縦横だけで折れる線の通り道を決める。
//!
//! 手順は階層レイアウトの定番（Sugiyama の方法）:
//! 1. 逆流する線を裏返して閉路をなくす
//! 2. 段を決める（ラベルの付いた線は、ラベルを置く段を1つ挟む）
//! 3. 段の中の順番を、線の交差が減るように並べ替える
//! 4. 横の位置を、線が短くまっすぐになるように決める
//! 5. 段のあいだに、線ごとの通り道（折れる高さ）を割り当てる
//!
//! 計算は「上から下」の向きで行い、最後に向き（[`Dir`]）に合わせて回す。
//! `order` は段の中の並びの軸、`rank` は段の進む軸。

use crate::simplex::{self, Arc};

/// 図の進む向き
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Down,
    Up,
    Right,
    Left,
}

impl Dir {
    fn horizontal(self) -> bool {
        matches!(self, Dir::Right | Dir::Left)
    }
}

pub(crate) struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
    /// 同じ段の箱のあいだ
    pub node_gap: f64,
    /// 線が箱から出てまっすぐ進む長さ（矢じりなどを置く）
    pub stub: f64,
    /// 同じ段の箱を、中央ではなく段の始まりにそろえる
    pub align_start: bool,
}

pub(crate) struct Node {
    pub w: f64,
    pub h: f64,
    pub group: Option<usize>,
    /// 線を辺の中央だけで受ける（ひし形・丸）
    pub center_port: bool,
}

pub(crate) struct Group {
    pub parent: Option<usize>,
    /// 題の大きさ。題が無ければ 0
    pub title: (f64, f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    Node(usize),
    Group(usize),
}

pub(crate) struct Edge {
    pub from: End,
    pub to: End,
    pub label: Option<(f64, f64)>,
    /// 端に添える文字の大きさ（多重度など）
    pub end_text: (f64, f64),
    /// 同じ箱から出る、同じ値の線は根元を1本にまとめる
    pub fan: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    fn contains(&self, (x, y): (f64, f64)) -> bool {
        x > self.x - 0.01
            && x < self.x + self.w + 0.01
            && y > self.y - 0.01
            && y < self.y + self.h + 0.01
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Route {
    /// `from` から `to` への折れ線。となり合う点は必ず縦か横に並ぶ
    pub points: Vec<(f64, f64)>,
    pub label: Option<Rect>,
    /// ラベルが枠の中にあるか（地の色が変わる）
    pub label_in_group: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Layout {
    pub w: f64,
    pub h: f64,
    pub nodes: Vec<Rect>,
    pub groups: Vec<Rect>,
    pub edges: Vec<Route>,
}

/// 枠の内側の余白
const PAD: f64 = 16.0;
/// 段のあいだを通る横線の間隔
const TRACK: f64 = 10.0;
/// 1つの辺から出る線の間隔
const PORT: f64 = 16.0;
/// つながっていない部分を並べるときの間隔と、折り返す幅
const PART_GAP: f64 = 36.0;
const PART_WIDTH: f64 = 760.0;
/// つながりのない箱を枠の中に並べるときの、1列（行）の数
const GRID: usize = 4;

/// `limit`（px）に収まるなら右向き、収まらなければ、幅の狭くなるほうを選ぶ。
/// 箱の大きさは向きで変わることがある（棒など）ので、`graph` は向きごとに作る
pub(crate) fn auto(graph: impl Fn(Dir) -> Graph, limit: f64) -> (Dir, Layout) {
    let right = layout(&graph(Dir::Right), Dir::Right);
    if right.w <= limit {
        return (Dir::Right, right);
    }
    let down = layout(&graph(Dir::Down), Dir::Down);
    if down.w < right.w {
        (Dir::Down, down)
    } else {
        (Dir::Right, right)
    }
}

pub(crate) fn layout(graph: &Graph, dir: Dir) -> Layout {
    let ends: Vec<(usize, usize)> = graph
        .edges
        .iter()
        .map(|e| (anchor(graph, e.from, true), anchor(graph, e.to, false)))
        .collect();
    let mut out = Layout {
        nodes: vec![Rect::default(); graph.nodes.len()],
        groups: vec![Rect::default(); graph.groups.len()],
        edges: vec![Route::default(); graph.edges.len()],
        ..Layout::default()
    };
    let (mut x, mut y, mut row) = (0.0, 0.0, 0.0f64);
    for part in parts(graph, &ends) {
        let mut work = Work::new(graph, dir, &ends, &part);
        let (w, h) = work.run(&mut out);
        if x > 0.0 && x + w > PART_WIDTH {
            y += row + PART_GAP;
            x = 0.0;
            row = 0.0;
        }
        work.shift(&mut out, x, y);
        out.w = out.w.max(x + w);
        out.h = out.h.max(y + h);
        x += w + PART_GAP;
        row = row.max(h);
    }
    out
}

/// 枠につながる線を、枠の中のどの箱につなぐか。出る線は枠の中で出口になる箱、入る線は入口になる箱
fn anchor(graph: &Graph, end: End, leaving: bool) -> usize {
    let group = match end {
        End::Node(n) => return n,
        End::Group(g) => g,
    };
    let inside = |n: usize| within(graph, graph.nodes[n].group, group);
    let members: Vec<usize> = (0..graph.nodes.len()).filter(|&n| inside(n)).collect();
    let is_open = |n: &usize| {
        !graph.edges.iter().any(|e| match (e.from, e.to) {
            (End::Node(a), End::Node(b)) if a != b && inside(a) && inside(b) => {
                if leaving {
                    a == *n
                } else {
                    b == *n
                }
            }
            _ => false,
        })
    };
    let found = if leaving {
        members.iter().rev().copied().find(|n| is_open(n))
    } else {
        members.iter().copied().find(|n| is_open(n))
    };
    found.or(members.first().copied()).unwrap_or(0)
}

/// `group` が `ancestor` そのものか、その中にあるか
fn within(graph: &Graph, mut group: Option<usize>, ancestor: usize) -> bool {
    while let Some(g) = group {
        if g == ancestor {
            return true;
        }
        group = graph.groups[g].parent;
    }
    false
}

/// 線と枠でつながっている箱どうしに分ける（書いた順）
fn parts(graph: &Graph, ends: &[(usize, usize)]) -> Vec<Vec<usize>> {
    fn find(up: &mut [usize], v: usize) -> usize {
        let mut v = v;
        while up[v] != v {
            up[v] = up[up[v]];
            v = up[v];
        }
        v
    }
    let n = graph.nodes.len();
    let mut up: Vec<usize> = (0..n + graph.groups.len()).collect();
    let mut join = |a: usize, b: usize| {
        let (a, b) = (find(&mut up, a), find(&mut up, b));
        // 小さい番号を代表にして、書いた順を保つ
        up[a.max(b)] = a.min(b);
    };
    for &(a, b) in ends {
        join(a, b);
    }
    for (i, node) in graph.nodes.iter().enumerate() {
        if let Some(g) = node.group {
            join(i, n + g);
        }
    }
    for (g, group) in graph.groups.iter().enumerate() {
        if let Some(p) = group.parent {
            join(n + g, n + p);
        }
    }
    let mut parts: Vec<(usize, Vec<usize>)> = Vec::new();
    for v in 0..n {
        let root = find(&mut up, v);
        match parts.iter_mut().find(|(r, _)| *r == root) {
            Some((_, part)) => part.push(v),
            None => parts.push((root, vec![v])),
        }
    }
    parts.into_iter().map(|(_, part)| part).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Node(usize),
    /// 段をまたぐ線の通過点
    Pass,
    Label,
}

/// 段の中に並べるもの
struct Vertex {
    kind: Kind,
    rank: usize,
    group: Option<usize>,
    /// 中心から左・右の端まで（並びの軸）
    left: f64,
    right: f64,
    /// 段の軸の厚み
    thick: f64,
}

/// となりの段へ渡る線の1区間
struct Seg {
    upper: usize,
    lower: usize,
    edge: Option<usize>,
    weight: i32,
    /// 箱の中心から、線の出る・入る位置までのずれ
    upper_port: f64,
    lower_port: f64,
}

/// 裏返したあとの線
struct Path {
    edge: usize,
    reversed: bool,
    /// 上の箱から下の箱までの頂点
    chain: Vec<usize>,
    segs: Vec<usize>,
}

struct Work<'a> {
    graph: &'a Graph,
    dir: Dir,
    ends: &'a [(usize, usize)],
    part: &'a [usize],
    groups: Vec<usize>,
    vertices: Vec<Vertex>,
    /// 箱の番号 → 頂点
    of_node: Vec<usize>,
    segs: Vec<Seg>,
    paths: Vec<Path>,
    loops: Vec<usize>,
    layers: Vec<Vec<usize>>,
    /// 枠の段の範囲
    span: Vec<(usize, usize)>,
}

impl<'a> Work<'a> {
    fn new(graph: &'a Graph, dir: Dir, ends: &'a [(usize, usize)], part: &'a [usize]) -> Self {
        let groups = (0..graph.groups.len())
            .filter(|&g| part.iter().any(|&n| within(graph, graph.nodes[n].group, g)))
            .collect();
        Work {
            graph,
            dir,
            ends,
            part,
            groups,
            vertices: Vec::new(),
            of_node: vec![usize::MAX; graph.nodes.len()],
            segs: Vec::new(),
            paths: Vec::new(),
            loops: Vec::new(),
            layers: Vec::new(),
            span: vec![(0, 0); graph.groups.len()],
        }
    }

    /// `(w, h)` を（並び, 段）の軸に直す
    fn axes(&self, (w, h): (f64, f64)) -> (f64, f64) {
        if self.dir.horizontal() {
            (h, w)
        } else {
            (w, h)
        }
    }

    fn run(&mut self, out: &mut Layout) -> (f64, f64) {
        self.vertices();
        self.order();
        self.ports();
        let (x, bounds) = self.positions();
        self.place(&x, &bounds, out)
    }

    /// 配置したものをまとめてずらす
    fn shift(&self, out: &mut Layout, dx: f64, dy: f64) {
        for &n in self.part {
            out.nodes[n].x += dx;
            out.nodes[n].y += dy;
        }
        for &g in &self.groups {
            out.groups[g].x += dx;
            out.groups[g].y += dy;
        }
        for edge in self
            .paths
            .iter()
            .map(|p| p.edge)
            .chain(self.loops.iter().copied())
        {
            let route = &mut out.edges[edge];
            for p in &mut route.points {
                *p = (p.0 + dx, p.1 + dy);
            }
            if let Some(label) = &mut route.label {
                label.x += dx;
                label.y += dy;
            }
        }
    }

    // ---- 1・2. 段 ----

    fn vertices(&mut self) {
        let graph = self.graph;
        for &n in self.part {
            self.of_node[n] = self.vertices.len();
            let node = &graph.nodes[n];
            let (order, thick) = self.axes((node.w, node.h));
            self.vertices.push(Vertex {
                kind: Kind::Node(n),
                rank: 0,
                group: node.group,
                left: order / 2.0,
                right: order / 2.0,
                thick,
            });
        }
        // 線（自分に戻る線は別に描く）
        let mut links = Vec::new();
        for (e, &(from, to)) in self.ends.iter().enumerate() {
            if self.of_node[from] == usize::MAX {
                continue;
            }
            if from == to {
                self.loops.push(e);
                let extra = self.loop_size(e);
                self.vertices[self.of_node[from]].right += extra;
            } else {
                links.push((e, self.of_node[from], self.of_node[to]));
            }
        }
        let reversed = back_edges(self.vertices.len(), &links);
        for (link, &back) in links.iter_mut().zip(&reversed) {
            if back {
                *link = (link.0, link.2, link.1);
            }
        }
        let grid = self.grid(&links);
        self.ranks(&links, &grid);

        let count = 1 + self.vertices.iter().map(|v| v.rank).max().unwrap_or(0);
        for &g in &self.groups {
            let ranks = || {
                self.vertices
                    .iter()
                    .filter(|v| within(graph, v.group, g))
                    .map(|v| v.rank)
            };
            self.span[g] = (ranks().min().unwrap_or(0), ranks().max().unwrap_or(0));
        }
        for ((e, upper, lower), reversed) in links.into_iter().zip(reversed) {
            self.path(e, upper, lower, reversed);
        }
        for (upper, lower) in grid {
            if self.vertices[upper].rank + 1 == self.vertices[lower].rank {
                self.segs.push(Seg {
                    upper,
                    lower,
                    edge: None,
                    weight: 1,
                    upper_port: 0.0,
                    lower_port: 0.0,
                });
            }
        }
        // 枠の途中の空いた段を埋め、ほかの箱が枠の中に入り込まないようにする
        for &g in &self.groups {
            for rank in self.span[g].0..=self.span[g].1 {
                let filled = self
                    .vertices
                    .iter()
                    .any(|v| v.rank == rank && within(graph, v.group, g));
                if !filled {
                    self.vertices.push(Vertex {
                        kind: Kind::Pass,
                        rank,
                        group: Some(g),
                        left: 1.0,
                        right: 1.0,
                        thick: 0.0,
                    });
                }
            }
        }
        self.weigh();
        self.layers = vec![Vec::new(); count];
    }

    /// 線をまっすぐに保つ強さ。枝分かれする側では曲がってよく、1本だけの側と途中はまっすぐにする
    fn weigh(&mut self) {
        let mut below = vec![0; self.vertices.len()];
        let mut above = vec![0; self.vertices.len()];
        for s in &self.segs {
            below[s.upper] += 1;
            above[s.lower] += 1;
        }
        for s in &mut self.segs {
            if s.edge.is_some() {
                let single = below[s.upper] == 1 && above[s.lower] == 1;
                s.weight = if single { 8 } else { 2 };
            }
        }
    }

    /// 自分に戻る線が並びの軸で使う幅
    fn loop_size(&self, edge: usize) -> f64 {
        let label = self.graph.edges[edge]
            .label
            .map_or(0.0, |size| self.axes(size).0 + 4.0);
        self.loop_reach() + 4.0 + label
    }

    /// 自分に戻る線が箱から離れる長さ
    fn loop_reach(&self) -> f64 {
        self.graph.stub.max(16.0)
    }

    /// 枠の中の、どこにもつながらない箱は、`GRID` 個ずつ次の段に送る
    fn grid(&self, links: &[(usize, usize, usize)]) -> Vec<(usize, usize)> {
        let mut pairs = Vec::new();
        for g in self.groups.iter().copied() {
            let free: Vec<usize> = (0..self.vertices.len())
                .filter(|&v| {
                    self.vertices[v].group == Some(g)
                        && !links.iter().any(|&(_, a, b)| a == v || b == v)
                })
                .collect();
            pairs.extend(
                free.iter()
                    .zip(free.iter().skip(GRID))
                    .map(|(&a, &b)| (a, b)),
            );
        }
        pairs
    }

    fn ranks(&mut self, links: &[(usize, usize, usize)], grid: &[(usize, usize)]) {
        let n = self.vertices.len();
        let mut arcs: Vec<Arc> = Vec::new();
        for &(e, from, to) in links {
            let labelled = self.graph.edges[e].label.is_some();
            arcs.push(Arc {
                from,
                to,
                len: if labelled { 2 } else { 1 },
                w: 2,
            });
        }
        arcs.extend(grid.iter().map(|&(from, to)| Arc {
            from,
            to,
            len: 1,
            w: 1,
        }));
        // 枠は上端と下端の仮の点を持ち、そのあいだを縮める（枠の中の箱が離れた段に散らないように）
        let top = |i: usize| n + 2 * i;
        let bottom = |i: usize| n + 2 * i + 1;
        let index = |g: usize| self.groups.iter().position(|&x| x == g);
        for (i, &g) in self.groups.iter().enumerate() {
            arcs.push(Arc {
                from: top(i),
                to: bottom(i),
                len: 0,
                w: 2,
            });
            if let Some(p) = self.graph.groups[g].parent.and_then(index) {
                for (from, to) in [(top(p), top(i)), (bottom(i), bottom(p))] {
                    arcs.push(Arc {
                        from,
                        to,
                        len: 0,
                        w: 0,
                    });
                }
            }
        }
        for (v, vertex) in self.vertices.iter().enumerate() {
            if let Some(i) = vertex.group.and_then(index) {
                for (from, to) in [(top(i), v), (v, bottom(i))] {
                    arcs.push(Arc {
                        from,
                        to,
                        len: 0,
                        w: 0,
                    });
                }
            }
        }
        // 枠につながる線は、枠の端より外に相手を置く。両立しないとき（枠を挟んで回る線など）は諦める
        for &(e, upper, lower) in links {
            let len = if self.graph.edges[e].label.is_some() {
                2
            } else {
                1
            };
            let (above, below) = self.frames_of(e, upper);
            if above.is_none() && below.is_none() {
                continue;
            }
            arcs.push(Arc {
                from: above.and_then(index).map_or(upper, bottom),
                to: below.and_then(index).map_or(lower, top),
                len,
                w: 0,
            });
            if !simplex::is_acyclic(n + 2 * self.groups.len(), &arcs) {
                arcs.pop();
            }
        }
        let ranks = simplex::solve(n + 2 * self.groups.len(), &arcs);
        let least = ranks[..n].iter().min().copied().unwrap_or(0);
        for (vertex, rank) in self.vertices.iter_mut().zip(&ranks) {
            vertex.rank = (rank - least) as usize;
        }
    }

    /// 線の上側・下側が枠につながっていれば、その枠。`upper` は上側の頂点
    fn frames_of(&self, edge: usize, upper: usize) -> (Option<usize>, Option<usize>) {
        let frame = |end: End| match end {
            End::Group(g) => Some(g),
            End::Node(_) => None,
        };
        let e = &self.graph.edges[edge];
        if self.of_node[self.ends[edge].0] == upper {
            (frame(e.from), frame(e.to))
        } else {
            (frame(e.to), frame(e.from))
        }
    }

    /// 段をまたぐ線を、段ごとの区間に分ける
    fn path(&mut self, edge: usize, upper: usize, lower: usize, reversed: bool) {
        let (first, last) = (self.vertices[upper].rank, self.vertices[lower].rank);
        let label = self.graph.edges[edge].label;
        // ラベルは、枠につながる線なら枠の外の区間に置く
        let (above, below) = self.frames_of(edge, upper);
        let from = above.map_or(first, |g| self.span[g].1).min(last);
        let to = below.map_or(last, |g| self.span[g].0).max(first);
        let middle = if from + 1 < to {
            from + (to - from) / 2
        } else {
            first + (last - first) / 2
        };
        let label_rank = label.map(|_| middle);
        let mut chain = vec![upper];
        for rank in first + 1..last {
            let group = self.passing_group(upper, lower, rank);
            let (kind, order, thick) = match label {
                Some(size) if label_rank == Some(rank) => {
                    let (order, thick) = self.axes(size);
                    (Kind::Label, order + 8.0, thick)
                }
                _ => (Kind::Pass, 8.0, 0.0),
            };
            chain.push(self.vertices.len());
            self.vertices.push(Vertex {
                kind,
                rank,
                group,
                left: order / 2.0,
                right: order / 2.0,
                thick,
            });
        }
        chain.push(lower);
        let mut segs = Vec::new();
        for pair in chain.windows(2) {
            segs.push(self.segs.len());
            self.segs.push(Seg {
                upper: pair[0],
                lower: pair[1],
                edge: Some(edge),
                weight: 2,
                upper_port: 0.0,
                lower_port: 0.0,
            });
        }
        self.paths.push(Path {
            edge,
            reversed,
            chain,
            segs,
        });
    }

    /// 通過点が属する枠。上の箱の枠が続くあいだはその中、下の箱の枠が始まったらその中、あいだは共通の枠
    fn passing_group(&self, upper: usize, lower: usize, rank: usize) -> Option<usize> {
        let graph = self.graph;
        let (from, to) = (self.vertices[upper].group, self.vertices[lower].group);
        let shared = |g: usize, other: Option<usize>| within(graph, other, g);
        let mut current = from;
        while let Some(g) = current {
            if shared(g, to) {
                break;
            }
            if self.span[g].1 >= rank {
                return Some(g);
            }
            current = graph.groups[g].parent;
        }
        let common = current;
        let mut current = to;
        while let Some(g) = current {
            if Some(g) == common {
                break;
            }
            if self.span[g].0 <= rank {
                return Some(g);
            }
            current = graph.groups[g].parent;
        }
        common
    }

    // ---- 3. 段の中の順番 ----

    fn order(&mut self) {
        let n = self.vertices.len();
        let mut down = vec![Vec::new(); n];
        let mut up = vec![Vec::new(); n];
        for s in &self.segs {
            down[s.upper].push(s.lower);
            up[s.lower].push(s.upper);
        }
        // 最初の並び: 上から線をたどった順
        let mut seen = vec![false; n];
        let mut starts: Vec<usize> = (0..n).collect();
        starts.sort_by_key(|&v| (!up[v].is_empty(), self.vertices[v].rank));
        for start in starts {
            let mut stack = vec![start];
            while let Some(v) = stack.pop() {
                if std::mem::replace(&mut seen[v], true) {
                    continue;
                }
                self.layers[self.vertices[v].rank].push(v);
                stack.extend(down[v].iter().rev());
            }
        }

        let mut best: Option<(usize, Vec<Vec<usize>>)> = None;
        for sweep in 0..16 {
            let weights = self.group_order();
            for r in 0..self.layers.len() {
                let keys = self.places();
                self.layers[r] = self.arrange(None, &self.layers[r], &keys, &weights);
            }
            if sweep > 0 {
                let ranks: Vec<usize> = if sweep % 2 == 1 {
                    (1..self.layers.len()).collect()
                } else {
                    (0..self.layers.len().saturating_sub(1)).rev().collect()
                };
                for r in ranks {
                    let places = self.places();
                    let near = if sweep % 2 == 1 { &up } else { &down };
                    let mut keys = places.clone();
                    for &v in &self.layers[r] {
                        if !near[v].is_empty() {
                            keys[v] = near[v].iter().map(|&u| places[u]).sum::<f64>()
                                / near[v].len() as f64;
                        }
                    }
                    self.layers[r] = self.arrange(None, &self.layers[r], &keys, &weights);
                }
            }
            self.swap_neighbours(&up, &down);
            let crossings = self.crossings();
            if best.as_ref().is_none_or(|(least, _)| crossings < *least) {
                best = Some((crossings, self.layers.clone()));
            }
            if crossings == 0 {
                break;
            }
        }
        if let Some((_, layers)) = best {
            self.layers = layers;
        }
    }

    /// 段の中での位置（0〜1）
    fn places(&self) -> Vec<f64> {
        let mut places = vec![0.0; self.vertices.len()];
        for layer in &self.layers {
            for (i, &v) in layer.iter().enumerate() {
                places[v] = (i as f64 + 0.5) / layer.len() as f64;
            }
        }
        places
    }

    /// 枠どうしの左右の順を決める値。どの段でも同じ順に並べ、枠が重ならないようにする
    fn group_order(&self) -> Vec<f64> {
        let places = self.places();
        let mut order = vec![0.0; self.graph.groups.len()];
        for &g in &self.groups {
            let inside: Vec<f64> = (0..self.vertices.len())
                .filter(|&v| within(self.graph, self.vertices[v].group, g))
                .map(|v| places[v])
                .collect();
            // 番号を足して、同じ値でも順を1つに決める
            order[g] = inside.iter().sum::<f64>() / inside.len().max(1) as f64 + g as f64 * 1e-7;
        }
        order
    }

    /// `parent` の直下にある枠のうち `v` を含むもの。`v` が直下の箱なら `None`
    fn child_group(&self, v: usize, parent: Option<usize>) -> Option<usize> {
        let mut found = None;
        let mut group = self.vertices[v].group;
        while group != parent {
            let g = group?;
            found = Some(g);
            group = self.graph.groups[g].parent;
        }
        found
    }

    /// 同じ枠のものをひとまとまりに保ったまま、`keys` の順に並べる
    fn arrange(
        &self,
        parent: Option<usize>,
        layer: &[usize],
        keys: &[f64],
        order: &[f64],
    ) -> Vec<usize> {
        let mut items: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
        for &v in layer {
            let group = self.child_group(v, parent);
            match items
                .iter_mut()
                .find(|(g, _)| group.is_some() && *g == group)
            {
                Some((_, inside)) => inside.push(v),
                None => items.push((group, vec![v])),
            }
        }
        let key =
            |inside: &[usize]| inside.iter().map(|&v| keys[v]).sum::<f64>() / inside.len() as f64;
        items.sort_by(|a, b| key(&a.1).total_cmp(&key(&b.1)));
        // 枠の来る位置はそのままに、枠だけを決まった順に入れ直す
        let slots: Vec<usize> = (0..items.len()).filter(|&i| items[i].0.is_some()).collect();
        let mut groups: Vec<_> = slots
            .iter()
            .map(|&i| std::mem::take(&mut items[i]))
            .collect();
        groups.sort_by(|a, b| order[a.0.expect("枠")].total_cmp(&order[b.0.expect("枠")]));
        for (slot, group) in slots.into_iter().zip(groups) {
            items[slot] = group;
        }
        items
            .into_iter()
            .flat_map(|(group, inside)| match group {
                Some(_) => self.arrange(group, &inside, keys, order),
                None => inside,
            })
            .collect()
    }

    /// 同じ枠のとなりどうしを、交差が減るなら入れ替える
    fn swap_neighbours(&mut self, up: &[Vec<usize>], down: &[Vec<usize>]) {
        for _ in 0..4 {
            let mut changed = false;
            for r in 0..self.layers.len() {
                for i in 1..self.layers[r].len() {
                    let places = self.places();
                    let (a, b) = (self.layers[r][i - 1], self.layers[r][i]);
                    if self.vertices[a].group != self.vertices[b].group {
                        continue;
                    }
                    let cross = |left: usize, right: usize| {
                        [up, down]
                            .iter()
                            .flat_map(|near| {
                                near[left]
                                    .iter()
                                    .flat_map(|&u| near[right].iter().map(move |&v| (u, v)))
                            })
                            .filter(|&(u, v)| places[u] > places[v])
                            .count()
                    };
                    if cross(b, a) < cross(a, b) {
                        self.layers[r].swap(i - 1, i);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn crossings(&self) -> usize {
        let places = self.places();
        let mut count = 0;
        for (i, a) in self.segs.iter().enumerate() {
            for b in &self.segs[i + 1..] {
                if self.vertices[a.upper].rank == self.vertices[b.upper].rank
                    && (places[a.upper] - places[b.upper]) * (places[a.lower] - places[b.lower])
                        < 0.0
                {
                    count += 1;
                }
            }
        }
        count
    }

    // ---- 4. 並びの軸の位置 ----

    /// 1つの辺から出る線を、つなぐ先の並びの順に、辺の上へ振り分ける
    fn ports(&mut self) {
        let places = self.places();
        let mut fans = vec![None; self.segs.len()];
        for path in &self.paths {
            if !path.reversed {
                fans[path.segs[0]] = self.graph.edges[path.edge].fan;
            }
        }
        for v in 0..self.vertices.len() {
            let Kind::Node(n) = self.vertices[v].kind else {
                continue;
            };
            for upper_side in [true, false] {
                // 根元をまとめる線は1つの口を使う
                let mut slots: Vec<(Option<u8>, Vec<usize>)> = Vec::new();
                for (s, seg) in self.segs.iter().enumerate() {
                    let here = if upper_side { seg.lower } else { seg.upper };
                    if here != v || seg.edge.is_none() {
                        continue;
                    }
                    let fan = if upper_side { None } else { fans[s] };
                    match slots.iter_mut().find(|(f, _)| fan.is_some() && *f == fan) {
                        Some((_, segs)) => segs.push(s),
                        None => slots.push((fan, vec![s])),
                    }
                }
                if slots.len() < 2 || self.graph.nodes[n].center_port {
                    continue;
                }
                let other = |s: &usize| {
                    let seg = &self.segs[*s];
                    places[if upper_side { seg.upper } else { seg.lower }]
                };
                let key = |segs: &[usize]| segs.iter().map(&other).sum::<f64>() / segs.len() as f64;
                slots.sort_by(|a, b| key(&a.1).total_cmp(&key(&b.1)));
                let step = slots
                    .iter()
                    .flat_map(|(_, segs)| segs)
                    .filter_map(|&s| self.segs[s].edge)
                    .map(|e| {
                        let (order, _) = self.axes(self.graph.edges[e].end_text);
                        if order > 0.0 { order + 12.0 } else { PORT }
                    })
                    .fold(PORT, f64::max);
                let wide = (slots.len() - 1) as f64 * step;
                // 口が入りきらなければ箱を広げる
                let vertex = &mut self.vertices[v];
                let grow = (wide / 2.0 + 14.0 - vertex.left).max(0.0);
                vertex.left += grow;
                vertex.right += grow;
                for (i, (_, segs)) in slots.iter().enumerate() {
                    let at = (i as f64 * step - wide / 2.0).round();
                    for &s in segs {
                        if upper_side {
                            self.segs[s].lower_port = at;
                        } else {
                            self.segs[s].upper_port = at;
                        }
                    }
                }
            }
        }
    }

    /// 枠の余白（並びの始め・終わり、段の始め・終わり）
    fn pads(&self, g: usize) -> [f64; 4] {
        let title = self.graph.groups[g].title.1;
        let head = if title > 0.0 { title + PAD } else { PAD };
        match self.dir {
            Dir::Down => [PAD, PAD, head, PAD],
            Dir::Up => [PAD, PAD, PAD, head],
            Dir::Right | Dir::Left => [head, PAD, PAD, PAD],
        }
    }

    fn gap(&self, a: usize, b: usize) -> f64 {
        let node = |v: usize| matches!(self.vertices[v].kind, Kind::Node(_));
        match (node(a), node(b)) {
            (true, true) => self.graph.node_gap,
            (false, false) => 10.0,
            _ => self.graph.node_gap * 0.7,
        }
    }

    /// 頂点の中心の位置と、枠の左右の端
    fn positions(&self) -> (Vec<f64>, Vec<(f64, f64)>) {
        let n = self.vertices.len();
        let left = |i: usize| n + 2 * i;
        let right = |i: usize| n + 2 * i + 1;
        let index = |g: usize| self.groups.iter().position(|&x| x == g).expect("枠");
        let mut hard: Vec<Arc> = Vec::new();
        let mut keep = |from: usize, to: usize, len: f64| {
            hard.push(Arc {
                from,
                to,
                len: len.ceil() as i32,
                w: 0,
            });
        };
        for (i, &g) in self.groups.iter().enumerate() {
            let pads = self.pads(g);
            let title = if self.dir.horizontal() {
                0.0
            } else {
                self.graph.groups[g].title.0 + 24.0
            };
            keep(left(i), right(i), title);
            if let Some(p) = self.graph.groups[g].parent {
                let outer = self.pads(p);
                keep(left(index(p)), left(i), outer[0]);
                keep(right(i), right(index(p)), outer[1]);
            }
            for (v, vertex) in self.vertices.iter().enumerate() {
                if vertex.group == Some(g) {
                    keep(left(i), v, vertex.left + pads[0]);
                    keep(v, right(i), vertex.right + pads[1]);
                }
            }
        }
        for layer in &self.layers {
            for pair in layer.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                // となり合う枠があれば、枠の端どうしを離す
                let common = self.common_group(a, b);
                let (from, from_edge) = match self.child_group(a, common) {
                    Some(g) => (right(index(g)), 0.0),
                    None => (a, self.vertices[a].right),
                };
                let (to, to_edge) = match self.child_group(b, common) {
                    Some(g) => (left(index(g)), 0.0),
                    None => (b, self.vertices[b].left),
                };
                keep(from, to, from_edge + to_edge + self.gap(a, b));
            }
        }
        let mut arcs = hard.clone();
        for i in 0..self.groups.len() {
            arcs.push(Arc {
                from: left(i),
                to: right(i),
                len: 0,
                w: 1,
            });
        }
        // |x[upper] + port - x[lower] - port| を、両方より左にある仮の点からの距離の和で表す
        let mut extra = n + 2 * self.groups.len();
        for seg in &self.segs {
            for (v, port) in [(seg.upper, seg.upper_port), (seg.lower, seg.lower_port)] {
                arcs.push(Arc {
                    from: extra,
                    to: v,
                    len: -(port as i32),
                    w: seg.weight,
                });
            }
            extra += 1;
        }
        let mut x = simplex::solve(extra, &arcs);
        x.truncate(n + 2 * self.groups.len());
        self.center(&mut x, &hard);

        // 枠を中身まで縮める
        let mut bounds = vec![(0.0, 0.0); self.graph.groups.len()];
        for (i, &g) in self.groups.iter().enumerate() {
            bounds[g] = (f64::from(x[left(i)]), f64::from(x[right(i)]));
        }
        (x[..n].iter().map(|&v| f64::from(v)).collect(), bounds)
    }

    fn common_group(&self, a: usize, b: usize) -> Option<usize> {
        let mut group = self.vertices[a].group;
        while let Some(g) = group {
            if within(self.graph, self.vertices[b].group, g) {
                return Some(g);
            }
            group = self.graph.groups[g].parent;
        }
        None
    }

    /// 線の長さの合計を変えずに、つながる先の真ん中へ寄せる（枝分かれの親を子の中央に置く）。
    /// まっすぐつながった並びは、ひとまとまりで動かして折れないようにする
    fn center(&self, x: &mut [i32], hard: &[Arc]) {
        let n = self.vertices.len();
        let mut below = vec![0; n];
        let mut above = vec![0; n];
        for s in &self.segs {
            below[s.upper] += 1;
            above[s.lower] += 1;
        }
        let offset = |s: &Seg, x: &[i32]| {
            (x[s.lower] + s.lower_port as i32) - (x[s.upper] + s.upper_port as i32)
        };
        let mut block: Vec<usize> = (0..x.len()).collect();
        for s in &self.segs {
            if below[s.upper] == 1 && above[s.lower] == 1 && offset(s, x) == 0 {
                let (from, to) = (block[s.lower], block[s.upper]);
                for b in &mut block {
                    if *b == from {
                        *b = to;
                    }
                }
            }
        }
        for round in 0..8 {
            let mut order: Vec<usize> = (0..n).filter(|&v| block[v] == v).collect();
            if round % 2 == 1 {
                order.reverse();
            }
            for b in order {
                let inside = |v: usize| block[v] == b;
                let mut pulls: Vec<(i32, i32)> = self
                    .segs
                    .iter()
                    .filter_map(|s| match (inside(s.upper), inside(s.lower)) {
                        (true, false) => Some((offset(s, x), s.weight)),
                        (false, true) => Some((-offset(s, x), s.weight)),
                        _ => None,
                    })
                    .collect();
                if pulls.is_empty() {
                    continue;
                }
                pulls.sort_unstable();
                let total: i32 = pulls.iter().map(|p| p.1).sum();
                let mut sum = 0;
                let mut by = 0;
                for (i, pull) in pulls.iter().enumerate() {
                    sum += pull.1;
                    if 2 * sum == total {
                        by = (pull.0 + pulls[i + 1].0) / 2;
                        break;
                    }
                    if 2 * sum > total {
                        by = pull.0;
                        break;
                    }
                }
                let slack = |a: &Arc| x[a.to] - x[a.from] - a.len;
                let least = hard
                    .iter()
                    .filter(|a| inside(a.to) && !inside(a.from))
                    .map(|a| -slack(a))
                    .max()
                    .unwrap_or(i32::MIN);
                let most = hard
                    .iter()
                    .filter(|a| inside(a.from) && !inside(a.to))
                    .map(slack)
                    .min()
                    .unwrap_or(i32::MAX);
                if least <= most {
                    let by = by.clamp(least, most);
                    for (v, at) in x.iter_mut().enumerate().take(n) {
                        if inside(v) {
                            *at += by;
                        }
                    }
                }
            }
        }
    }

    // ---- 5. 段の軸の位置と、線の通り道 ----

    fn place(&self, x: &[f64], bounds: &[(f64, f64)], out: &mut Layout) -> (f64, f64) {
        let layers = self.layers.len();
        let mut thick = vec![0.0f64; layers];
        for v in &self.vertices {
            thick[v.rank] = thick[v.rank].max(v.thick);
        }
        // 枠の端が段からはみ出す長さ
        let mut before = vec![0.0; self.graph.groups.len()];
        let mut after = vec![0.0; self.graph.groups.len()];
        let mut open = vec![0.0f64; layers + 1];
        let mut close = vec![0.0f64; layers + 1];
        for &g in &self.groups {
            before[g] = self.overhang(g, true);
            after[g] = self.overhang(g, false);
            let (first, last) = self.span[g];
            open[first] = open[first].max(before[g]);
            close[last] = close[last].max(after[g]);
        }
        let mut turns = vec![0.0; self.segs.len()];
        let mut gaps = vec![0.0; layers];
        for r in 0..layers.saturating_sub(1) {
            let stub = self.stub(r);
            let (tracks, count) = self.tracks(r, x);
            let base = close[r] + stub;
            for (s, track) in tracks {
                turns[s] = base + track as f64 * TRACK;
            }
            gaps[r] = base + count.saturating_sub(1) as f64 * TRACK + stub + open[r + 1];
        }
        let tops = |thick: &[f64]| {
            let mut tops = vec![open[0]; layers];
            for r in 1..layers {
                tops[r] = tops[r - 1] + thick[r - 1] + gaps[r - 1];
            }
            tops
        };
        if self.dir.horizontal() {
            for &g in &self.groups {
                let (first, last) = self.span[g];
                let at = tops(&thick);
                let wide = at[last] + thick[last] + after[g] - (at[first] - before[g]);
                let need = self.graph.groups[g].title.0 + 24.0;
                thick[last] += (need - wide).max(0.0);
            }
        }
        let tops = tops(&thick);
        let total = tops[layers - 1] + thick[layers - 1] + close[layers - 1];

        // 並びの軸の範囲
        let mut low = f64::MAX;
        let mut high = f64::MIN;
        for (v, vertex) in self.vertices.iter().enumerate() {
            low = low.min(x[v] - vertex.left);
            high = high.max(x[v] + vertex.right);
        }
        for &g in &self.groups {
            low = low.min(bounds[g].0);
            high = high.max(bounds[g].1);
        }
        let turn = |(a, b): (f64, f64)| match self.dir {
            Dir::Down => (a - low, b),
            Dir::Up => (a - low, total - b),
            Dir::Right => (b, a - low),
            Dir::Left => (total - b, a - low),
        };
        let rect = |a: f64, b: f64, order: f64, rank: f64| {
            let (p, q) = (turn((a, b)), turn((a + order, b + rank)));
            Rect {
                x: p.0.min(q.0),
                y: p.1.min(q.1),
                w: (p.0 - q.0).abs(),
                h: (p.1 - q.1).abs(),
            }
        };
        let middle = |v: usize| {
            let vertex = &self.vertices[v];
            let size = if self.graph.align_start {
                vertex.thick
            } else {
                thick[vertex.rank]
            };
            tops[vertex.rank] + size / 2.0
        };

        let mut frames = vec![Rect::default(); self.graph.groups.len()];
        for &g in &self.groups {
            let (first, last) = self.span[g];
            let start = tops[first] - before[g];
            frames[g] = Rect {
                x: bounds[g].0,
                y: start,
                w: bounds[g].1 - bounds[g].0,
                h: tops[last] + thick[last] + after[g] - start,
            };
            let f = frames[g];
            out.groups[g] = rect(f.x, f.y, f.w, f.h);
        }
        for (v, vertex) in self.vertices.iter().enumerate() {
            if let Kind::Node(node) = vertex.kind {
                out.nodes[node] = rect(
                    x[v] - vertex.left,
                    middle(v) - vertex.thick / 2.0,
                    vertex.left * 2.0,
                    vertex.thick,
                );
            }
        }
        for path in &self.paths {
            let edge = &self.graph.edges[path.edge];
            let mut points = Vec::new();
            for &s in &path.segs {
                let seg = &self.segs[s];
                let (upper, lower) = (&self.vertices[seg.upper], &self.vertices[seg.lower]);
                let (a, b) = (x[seg.upper] + seg.upper_port, x[seg.lower] + seg.lower_port);
                let at = tops[upper.rank] + thick[upper.rank] + turns[s];
                points.push((a, middle(seg.upper) + upper.thick / 2.0));
                points.push((a, at));
                points.push((b, at));
                points.push((b, middle(seg.lower) - lower.thick / 2.0));
            }
            let mut points = tidy(points);
            let (from, to) = if path.reversed {
                (edge.to, edge.from)
            } else {
                (edge.from, edge.to)
            };
            if let End::Group(g) = from {
                points = leave(points, &frames[g]);
            }
            if let End::Group(g) = to {
                points.reverse();
                points = leave(points, &frames[g]);
                points.reverse();
            }
            if path.reversed {
                points.reverse();
            }
            let route = &mut out.edges[path.edge];
            route.points = points.into_iter().map(turn).collect();
            if let Some(&v) = path
                .chain
                .iter()
                .find(|&&v| self.vertices[v].kind == Kind::Label)
            {
                let vertex = &self.vertices[v];
                let half = vertex.left - 4.0;
                route.label = Some(rect(
                    x[v] - half,
                    middle(v) - vertex.thick / 2.0,
                    half * 2.0,
                    vertex.thick,
                ));
                route.label_in_group = vertex.group.is_some();
            }
        }
        let mut used = vec![0.0; self.vertices.len()];
        for &e in &self.loops {
            let v = self.of_node[self.ends[e].0];
            let vertex = &self.vertices[v];
            let side = x[v] + vertex.left;
            let reach = side + used[v] + self.loop_reach();
            // 端に文字を添える線は、行きと帰りを離す
            let (_, text) = self.axes(self.graph.edges[e].end_text);
            let half = (vertex.thick / 4.0).min(if text > 0.0 { 22.0 } else { 10.0 });
            let y = middle(v);
            out.edges[e].points = [
                (side, y - half),
                (reach, y - half),
                (reach, y + half),
                (side, y + half),
            ]
            .map(turn)
            .into();
            if let Some(size) = self.graph.edges[e].label {
                let (order, rank) = self.axes(size);
                out.edges[e].label = Some(rect(reach + 4.0, y - rank / 2.0, order, rank));
                out.edges[e].label_in_group = vertex.group.is_some();
            }
            used[v] += self.loop_size(e);
        }
        let size = (high - low, total);
        if self.dir.horizontal() {
            (size.1, size.0)
        } else {
            size
        }
    }

    /// 枠の端が、いちばん端の段からはみ出す長さ（同じ段で始まる・終わる内側の枠の分も足す）
    fn overhang(&self, g: usize, start: bool) -> f64 {
        let edge = |g: usize| {
            if start {
                self.span[g].0
            } else {
                self.span[g].1
            }
        };
        let inner = self
            .groups
            .iter()
            .filter(|&&c| self.graph.groups[c].parent == Some(g) && edge(c) == edge(g))
            .map(|&c| self.overhang(c, start))
            .fold(0.0, f64::max);
        self.pads(g)[if start { 2 } else { 3 }] + inner
    }

    /// 段 `rank` の下で、線が箱から出てまっすぐ進む長さ
    fn stub(&self, rank: usize) -> f64 {
        self.segs
            .iter()
            .filter(|s| self.vertices[s.upper].rank == rank)
            .filter_map(|s| s.edge)
            .map(|e| {
                let (_, text) = self.axes(self.graph.edges[e].end_text);
                if text > 0.0 { text + 16.0 } else { 0.0 }
            })
            .fold(self.graph.stub, f64::max)
    }

    /// 段 `rank` の下で折れる線に、重ならない通り道を割り当てる。戻り値は（区間, 通り道の番号）と、通り道の数
    fn tracks(&self, rank: usize, x: &[f64]) -> (Vec<(usize, usize)>, usize) {
        struct Hop {
            fan: Option<(usize, u8)>,
            top: f64,
            bottoms: Vec<f64>,
            segs: Vec<usize>,
            low: f64,
            high: f64,
        }
        let mut hops: Vec<Hop> = Vec::new();
        for path in &self.paths {
            for (i, &s) in path.segs.iter().enumerate() {
                let seg = &self.segs[s];
                if self.vertices[seg.upper].rank != rank {
                    continue;
                }
                let (a, b) = (x[seg.upper] + seg.upper_port, x[seg.lower] + seg.lower_port);
                let fan = self.graph.edges[path.edge]
                    .fan
                    .filter(|_| i == 0 && !path.reversed)
                    .map(|f| (seg.upper, f));
                if (a - b).abs() < 0.5 {
                    continue;
                }
                match hops.iter_mut().find(|h| fan.is_some() && h.fan == fan) {
                    Some(hop) => {
                        hop.bottoms.push(b);
                        hop.segs.push(s);
                        hop.low = hop.low.min(b);
                        hop.high = hop.high.max(b);
                    }
                    None => hops.push(Hop {
                        fan,
                        top: a,
                        bottoms: vec![b],
                        segs: vec![s],
                        low: a.min(b),
                        high: a.max(b),
                    }),
                }
            }
        }
        // `above` を上の通り道にしたときの交差の数。縦の線が重なって見分けられなくなる形は重く数える
        let cost = |above: &Hop, below: &Hop| {
            let crosses = |at: f64, h: &Hop| usize::from(at > h.low + 0.5 && at < h.high - 0.5);
            let overlaps: usize = above
                .bottoms
                .iter()
                .filter(|&&b| (b - below.top).abs() < 4.0)
                .count();
            crosses(below.top, above)
                + above
                    .bottoms
                    .iter()
                    .map(|&b| crosses(b, below))
                    .sum::<usize>()
                + overlaps * 20
        };
        hops.sort_by(|a, b| a.low.total_cmp(&b.low));
        for _ in 0..hops.len() {
            let mut changed = false;
            for i in 1..hops.len() {
                if cost(&hops[i], &hops[i - 1]) < cost(&hops[i - 1], &hops[i]) {
                    hops.swap(i - 1, i);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut tracks: Vec<usize> = Vec::new();
        for (i, hop) in hops.iter().enumerate() {
            let track = (0..i)
                .filter(|&j| hops[j].low < hop.high + 8.0 && hop.low < hops[j].high + 8.0)
                .map(|j| tracks[j] + 1)
                .max()
                .unwrap_or(0);
            tracks.push(track);
        }
        let count = tracks.iter().max().map_or(0, |t| t + 1);
        let assigned = hops
            .iter()
            .zip(&tracks)
            .flat_map(|(hop, &t)| hop.segs.iter().map(move |&s| (s, t)))
            .collect();
        (assigned, count)
    }
}

/// 深さ優先でたどり、たどっている途中の箱へ戻る線を見つける
fn back_edges(n: usize, links: &[(usize, usize, usize)]) -> Vec<bool> {
    let mut out = vec![Vec::new(); n];
    let mut entered = vec![false; n];
    for (i, &(_, from, to)) in links.iter().enumerate() {
        out[from].push(i);
        entered[to] = true;
    }
    let mut back = vec![false; links.len()];
    // 0: まだ、1: たどっている途中、2: 済み
    let mut state = vec![0u8; n];
    let mut starts: Vec<usize> = (0..n).collect();
    starts.sort_by_key(|&v| entered[v]);
    for start in starts {
        if state[start] != 0 {
            continue;
        }
        state[start] = 1;
        let mut stack = vec![(start, 0)];
        while let Some((v, next)) = stack.last_mut() {
            let v = *v;
            let Some(&i) = out[v].get(*next) else {
                state[v] = 2;
                stack.pop();
                continue;
            };
            *next += 1;
            let to = links[i].2;
            match state[to] {
                0 => {
                    state[to] = 1;
                    stack.push((to, 0));
                }
                1 => back[i] = true,
                _ => {}
            }
        }
    }
    back
}

/// 重なる点と、まっすぐな途中の点を除く
fn tidy(points: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let same = |a: f64, b: f64| (a - b).abs() < 0.5;
    let mut out: Vec<(f64, f64)> = Vec::new();
    for p in points {
        if out.last().is_some_and(|q| same(q.0, p.0) && same(q.1, p.1)) {
            continue;
        }
        if let [.., a, b] = out[..]
            && ((same(a.0, b.0) && same(b.0, p.0)) || (same(a.1, b.1) && same(b.1, p.1)))
        {
            out.pop();
        }
        out.push(p);
    }
    out
}

/// 枠の中から始まる折れ線を、枠の縁から始まるように切る
fn leave(points: Vec<(f64, f64)>, frame: &Rect) -> Vec<(f64, f64)> {
    let Some(first_out) = points.iter().position(|&p| !frame.contains(p)) else {
        return points;
    };
    if first_out == 0 {
        return points;
    }
    let (a, b) = (points[first_out - 1], points[first_out]);
    let cut = (
        b.0.clamp(frame.x, frame.x + frame.w),
        b.1.clamp(frame.y, frame.y + frame.h),
    );
    let cut = if (a.0 - b.0).abs() < 0.5 {
        (a.0, cut.1)
    } else {
        (cut.0, a.1)
    };
    let mut out = vec![cut];
    out.extend(&points[first_out..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(group: Option<usize>) -> Node {
        Node {
            w: 80.0,
            h: 34.0,
            group,
            center_port: false,
        }
    }

    fn edge(from: usize, to: usize, label: bool) -> Edge {
        Edge {
            from: End::Node(from),
            to: End::Node(to),
            label: label.then_some((40.0, 16.0)),
            end_text: (0.0, 0.0),
            fan: Some(0),
        }
    }

    fn graph(nodes: Vec<Node>, edges: Vec<Edge>, groups: Vec<Group>) -> Graph {
        Graph {
            nodes,
            edges,
            groups,
            node_gap: 28.0,
            stub: 16.0,
            align_start: false,
        }
    }

    fn overlap(a: &Rect, b: &Rect) -> bool {
        a.x + a.w > b.x + 0.5
            && b.x + b.w > a.x + 0.5
            && a.y + a.h > b.y + 0.5
            && b.y + b.h > a.y + 0.5
    }

    fn inside(a: &Rect, outer: &Rect) -> bool {
        a.x >= outer.x - 0.5
            && a.y >= outer.y - 0.5
            && a.x + a.w <= outer.x + outer.w + 0.5
            && a.y + a.h <= outer.y + outer.h + 0.5
    }

    /// 重ならない・枠からはみ出さない・線は縦横だけ・全体の大きさに収まる
    fn assert_sound(g: &Graph, l: &Layout, what: &str) {
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: l.w,
            h: l.h,
        };
        for (i, a) in l.nodes.iter().enumerate() {
            assert!(
                inside(a, &whole),
                "{what}: 箱 {i} が外に出ている {a:?} {whole:?}"
            );
            for (j, b) in l.nodes.iter().enumerate().skip(i + 1) {
                assert!(!overlap(a, b), "{what}: 箱 {i} と {j} が重なる");
            }
            for (j, frame) in l.groups.iter().enumerate() {
                if within(g, g.nodes[i].group, j) {
                    assert!(inside(a, frame), "{what}: 箱 {i} が枠 {j} からはみ出す");
                } else {
                    assert!(!overlap(a, frame), "{what}: 箱 {i} が枠 {j} に入り込む");
                }
            }
        }
        for i in 0..l.groups.len() {
            for j in i + 1..l.groups.len() {
                if !within(g, Some(i), j) && !within(g, Some(j), i) {
                    assert!(
                        !overlap(&l.groups[i], &l.groups[j]),
                        "{what}: 枠 {i} と {j}"
                    );
                }
            }
        }
        for (i, route) in l.edges.iter().enumerate() {
            assert!(route.points.len() >= 2, "{what}: 線 {i} が無い");
            for p in route.points.windows(2) {
                let straight = (p[0].0 - p[1].0).abs() < 0.6 || (p[0].1 - p[1].1).abs() < 0.6;
                assert!(straight, "{what}: 線 {i} が斜め {:?}", route.points);
            }
            if let Some(label) = &route.label {
                assert!(inside(label, &whole), "{what}: ラベル {i} が外に出ている");
                for (n, b) in l.nodes.iter().enumerate() {
                    assert!(!overlap(label, b), "{what}: ラベル {i} と箱 {n}");
                }
            }
        }
    }

    #[test]
    fn random_graphs_never_overlap_in_any_direction() {
        let mut seed = 11u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as usize % n
        };
        for round in 0..150 {
            let groups: Vec<Group> = (0..next(5))
                .map(|i| Group {
                    parent: (i > 0 && next(2) == 0).then(|| next(i)),
                    title: (60.0, 20.0),
                })
                .collect();
            let n = 2 + next(10);
            let mut nodes: Vec<Node> = (0..n)
                .map(|_| node((!groups.is_empty() && next(3) > 0).then(|| next(groups.len()))))
                .collect();
            // 空の枠は作らない（記法の側で誤りにする）
            nodes.extend((0..groups.len()).map(|g| node(Some(g))));
            let count = nodes.len();
            let edges = (0..next(16))
                .map(|_| edge(next(count), next(count), next(3) == 0))
                .collect();
            let g = graph(nodes, edges, groups);
            for dir in [Dir::Down, Dir::Up, Dir::Right, Dir::Left] {
                assert_sound(&g, &layout(&g, dir), &format!("{round} {dir:?}"));
            }
        }
    }

    #[test]
    fn a_chain_is_straight_and_a_parent_sits_between_its_children() {
        let nodes = (0..5).map(|_| node(None)).collect();
        let g = graph(
            nodes,
            vec![
                edge(0, 1, false),
                edge(1, 2, false),
                edge(2, 3, true),
                edge(2, 4, true),
            ],
            vec![],
        );
        let l = layout(&g, Dir::Down);
        let center = |i: usize| l.nodes[i].x + l.nodes[i].w / 2.0;
        assert_eq!(center(0), center(1));
        assert_eq!(center(1), center(2));
        assert!((center(2) - (center(3) + center(4)) / 2.0).abs() <= 1.0);
        assert_eq!(l.edges[0].points.len(), 2, "まっすぐ");
        assert!(l.nodes[0].y < l.nodes[1].y && l.nodes[2].y < l.nodes[3].y);
        let r = layout(&g, Dir::Right);
        assert!(r.nodes[0].x < r.nodes[1].x && r.nodes[0].y == r.nodes[1].y);
    }

    #[test]
    fn edges_to_a_group_stop_at_its_frame() {
        let groups = vec![Group {
            parent: None,
            title: (40.0, 20.0),
        }];
        let mut into = edge(0, 1, false);
        into.to = End::Group(0);
        // 枠を出る線のラベルは、枠の外に置く
        let mut out = edge(1, 3, true);
        out.from = End::Group(0);
        let g = graph(
            vec![node(None), node(Some(0)), node(Some(0)), node(None)],
            vec![into, edge(1, 2, false), edge(1, 2, true), out],
            groups,
        );
        let l = layout(&g, Dir::Down);
        let end = *l.edges[0].points.last().unwrap();
        assert!(
            (end.1 - l.groups[0].y).abs() < 0.6,
            "{end:?} {:?}",
            l.groups[0]
        );
        let label = l.edges[3].label.unwrap();
        assert!(!overlap(&label, &l.groups[0]) && !l.edges[3].label_in_group);
    }

    #[test]
    fn unconnected_boxes_wrap_into_rows() {
        let g = graph((0..20).map(|_| node(None)).collect(), vec![], vec![]);
        let l = layout(&g, Dir::Down);
        assert!(l.w <= PART_WIDTH && l.h > 100.0);
        assert_sound(&g, &l, "grid");
    }
}
