# Engineering of the Compared Extractors

We compare `egg-worklist` (egg's extractor), `prio-queue` (Dijkstra-style extraction over the whole
e-graph), uniform cost search and the two A\* extractors. To make the comparison measure the
algorithms rather than how carefully each one was written, they share the same implementation-level
optimizations wherever the algorithm allows. This note records what is in the code and why, what was
tried and dropped, and what is still open.

The most important one is not in the extractors at all: the gym hands every extractor an indexed
e-graph. Beyond that, the A\* extractors (`a_star_interleaved.rs`, `a_star_two_phase.rs`) and
uniform cost search (`uniform_cost_search.rs`) share the optimizations in section 1. `egg-worklist`
(`egg_worklist.rs`) and `prio-queue` (`prio_queue.rs`) get those that fit their algorithms; see
their own sections. Sections 2 and 3 list ideas that were tried and dropped. Code comments refer to
these sections by their labels, such as `#1.2`.

None of the kept optimizations changes what the extractors compute. A\* and UCS resolve the same
e-classes the plain algorithms would, and `egg-worklist` makes the same choices as egg. Only the
bucket queue (#1.4) changes the order among equal-cost entries.

The original ablation study, with per-suite tables, is in git history (under different labels):
`git show f686989:a_star_optimizations.md`.

## The indexed e-graph

`egraph-serialize` refers to e-classes and e-nodes by string ids, stored in `IndexMap`s hashed with
SipHash. Every lookup hashes a string: in the original A\* code, a single branch e-node caused
around ten such lookups over its lifetime. At first, each extractor worked around this on its own
(#1.1 below, and class indices in `egg-worklist`), and to different degrees.

Now the gym converts each input e-graph once, before any timing, into an `EGraph`
(`src/extract/egraph.rs`; the library's type is imported as `SerializedEGraph`). E-classes and
e-nodes are dense `u32` indices, each e-node's children are e-class indices, and each e-class lists
its e-nodes and its parent e-nodes. It only contains what an e-graph library maintains anyway: egg
also uses integer ids and keeps parent lists. Anything else an extractor needs, it computes itself,
so that this work counts towards its time.

All extractors use it. The ILP extractors still work with string ids internally, and are wrapped to
fit the interface (`serialized.rs`).

On the main suites, it made `egg-worklist` about 5× faster in total, UCS about 3.4×, and both A\*
extractors about 2.9×. As UCS gained more than A\*, interleaved A\* went from about 8% faster than
UCS in total to about 5% slower. No extractor's choices changed: this was checked on every e-class
of every data file, for every extractor except `faster-greedy-dag`, whose results vary from run to
run anyway. The one regression is `egg-worklist` on `constructed` (about 30% slower), for reasons
not found yet.

## 1. What the A\* and UCS extractors do

### 1.1 Dense indices

The original A\* extractors looked each e-node up once and then referred to it by its position in
the `IndexMap`. This was by far the biggest win of the ablation study: it roughly halved the
runtime. The indexed e-graph now does this for every extractor, and for e-classes too.

### 1.2 Delay counters instead of child sets

A branch e-node counts its unresolved child *occurrences*, not its distinct child e-classes, and is
registered as a parent once per occurrence. For `mul(x, x)`, the counter starts at 2 and resolving
`x` decrements it twice. This avoids allocating a hash set per e-node to deduplicate children. When
the counter reaches 0, the e-node's cost is computed once with `common::node_cost`. It made every
suite faster, by about 10% overall.

The first version summed child costs incrementally as they resolved. That is slightly cheaper, but it
adds the costs in resolution order rather than child order, which can change the last bit of a
float, and it only works for additive cost functions. The counter-plus-`node_cost` version supports
any cost function.

### 1.3 Cost carried in the queue entry

A ready e-node's bottom-up cost travels with its queue entry (for example
`Action::Assign(node, cost)`), so there is no separate map to write and read it back from. The cost
must not be recovered as `merit - td_cost`: floating-point subtraction loses precision when
`td_cost` is much larger than the bottom-up cost. The win was modest (5–9%).

### 1.4 Bucket queue

The priority queue is `common::BucketQueue`, a `BTreeMap<Cost, Vec<T>>`. Most suites have only a
handful of distinct node costs, so the map has few keys and most operations are a `Vec` push or pop.
It made interleaved A\* about 18% faster overall, with the same worst-case complexity as a binary
heap.

There are two things to keep in mind when reading benchmark results:

- **Many distinct costs.** On `constructed` and `rover`, most buckets hold one or two entries and the
  queue is slower than a binary heap (`constructed` about 18% slower).
- **Last-in, first-out ties.** Within a bucket, the newest entry pops first. Usually this helps,
  because freshly queued assignments are processed right away. Occasionally it explores a useless
  plateau of equal-cost entries first. Single `herbie` instances swing by 2–3× in either direction
  because of this, so outliers may come from tie order rather than from the algorithm.

### 1.5 Dense arrays for per-extraction state

All per-e-class state (top-down cost, resolved cost) and per-e-node state (delay counters, #1.2) is
kept in arrays indexed by e-class and e-node, rather than in hash maps keyed by index. So is the
result: `ExtractionResult` is an array of chosen e-nodes indexed by e-class. An e-node without a
delay counter, which used to be absent from the map, has a counter of 0, which is also what the
counter of an e-node that is done waiting drops to. Neither is decremented again.

This costs time proportional to the whole e-graph on every extraction, as the arrays are allocated
and initialized up front, even when only a small part of the e-graph is explored. It was dropped
for that reason at first (see #3.1). Re-measured on the current code, it is faster on every suite:
total time on all suites went down to 0.59× (two-phase A\*), 0.62× (interleaved A\*) and 0.50×
(UCS). Per suite, the range is 0.36–0.95× for two-phase A\*, 0.48–1.04× for interleaved A\* (only
`flexc` is about 4% slower, within noise) and 0.25–0.71× for UCS. The largest gains are on `egg`,
`set_covering` and `maxsat`. Making only `ExtractionResult` an array was neutral (0.98–0.99×).
As UCS gained the most, it is now further ahead of both A\* extractors than the ratios elsewhere in
this note say.

## What `egg-worklist` does

`egg-worklist` reproduces the extractor on egg's `main` branch. It is a FIFO worklist of e-classes,
and popping an e-class re-evaluates all of its e-nodes. Its engineering must not change egg's
algorithm: it queues the same e-classes in the same order and picks the same e-nodes as a direct
port. This was checked on every e-class of every data file.

That rules out #1.2, #1.3 and #1.4, which are part of how Dijkstra-style extraction works: an e-node
waits for all of its children, and e-classes are resolved cheapest first. What it does instead:

- **Arrays per e-class.** Costs, chosen e-nodes and "already queued" flags are arrays indexed by
  e-class, rather than hash maps and a hash set, as in #1.5. The worklist starts with every
  e-class, so `egg-worklist` touches the whole e-graph anyway.
- **Choices kept in the result.** Since `ExtractionResult` is an array indexed by e-class (#1.5),
  the chosen e-nodes are written to it directly on every improvement, instead of into a separate
  array that is copied into the result at the end. Together with that array becoming the result,
  this made `egg-worklist` about 11% faster in total (0.79–0.96× per suite).
- **Parents as in egg.** A parent e-class is listed once per child occurrence, and duplicates are
  skipped as already queued. Deduplicating the parent e-classes up front was about 10% slower
  overall.

Matching the engineering of A\* and UCS made `egg-worklist` about 4× faster than a direct port, and
the indexed e-graph made it about 5× faster again. Both changed the comparison considerably. On the
main suites, A\* and UCS went from about 21× faster than `egg-worklist` in total, to about 5.5×, to
about 3.3× now. Interleaved A\* is far ahead on `flexc` (about 45×), ahead on `herbie`, `babble` and
`eggcc-bril`, and slower on `egg`, `diospyros`, `lean-egg`, `rover`, `tensat` and `impress`.

`egg-worklist` always computes costs for the whole e-graph, whatever the root, while A\* and UCS
only explore what the root needs. Their lead comes from `flexc`, `herbie` and `babble`, whose
e-graphs contain dozens of roots each, so a single root typically needs only part of its e-graph.

## What `prio-queue` does

`prio-queue` is Dijkstra-style extraction over the whole e-graph: starting from every leaf, it
resolves every e-class once, cheapest first, regardless of the root. It is what UCS does, without
restricting itself to the e-classes the root can reach and without stopping early.

It uses #1.2, #1.3 and #1.4. Like `egg-worklist`, it keeps its state in arrays rather than hash
maps, and it uses the e-graph's parent lists rather than collecting its own, since it touches the
whole e-graph anyway. This made it about 4.7× faster in total on the main suites (2.6–9× per
suite). The exception is `constructed`, which got about 10% slower: its thousands of distinct costs
are the bucket queue's weak spot (#1.4). Tree costs are unchanged; this was checked on every data
file. Because the bucket queue orders ties differently, it sometimes picks another, equally cheap
e-node.

Against `egg-worklist`, it is about even: 0.86× in total on the main suites, and 1.03× with equal
weight per suite. It trades `egg-worklist`'s re-evaluations (1–6 per e-node on these suites) for a
higher cost per e-node (about 10–50 ns, against 3–12 ns per `egg-worklist` evaluation), and the
balance goes either way. On suites where a root reaches the whole e-graph, it is 2–3× faster than
UCS, which does the same work there with bookkeeping kept proportional to what it explores.

## Variants without their own parent lists (`-no-parents`)

UCS and both A\* extractors also exist as `-no-parents` versions. These don't collect the parents
of each reached e-class during the search. When an e-class is resolved, they walk the e-graph's
parent list for it instead, and skip the e-nodes they haven't visited (those without a delay
counter).

This saves a parent list per reached e-class and a push per visited child occurrence. But the
e-graph's lists contain every parent in the e-graph, including those the search never visits, so
which effect wins depends on how much of the e-graph an extraction explores:

- In total time on the main suites, the `-no-parents` versions are faster by 7% (UCS), 12%
  (two-phase A\*) and 10% (interleaved A\*). Over roots where either version takes at least 100 µs,
  they are 6–9% faster in the geometric mean, and faster on about three quarters of those roots.
- Small extractions in e-graphs with widely shared e-classes get slower. On `herbie`, whose roots
  typically take about 25 µs and whose e-classes have up to thousands of parents, the `-no-parents`
  versions are 1.5–1.9× slower in the geometric mean over all roots. Interleaved A\* is also about
  13% slower on `rover`, where it explores only a small part of e-graphs whose most shared e-classes
  have tens of thousands of parents.

As UCS gains slightly more than interleaved A\*, interleaved A\* is 0.97× as fast as UCS in total
on the main suites with both `-no-parents`, against 0.94× with both keeping their own lists.

## 2. Tried and dropped: search-space pruning

Each of these preserves optimality. Where re-measured on the current code, the result is given
relative to it, as total time on the main suites.

- **2.1 Dominated e-nodes.** All leaves of an e-class have the same top-down cost, so only the
  cheapest leaf matters. A branch e-node whose own cost is at least that of the cheapest leaf can
  never beat it (assuming non-negative, additive costs). Finding them needs a second pass over each
  e-class' e-nodes. Originally, that pass hashed every e-node's id again, and both A\* extractors got
  about 6% slower. Re-measured, it is still 1–2% slower for A\* and UCS. It is faster on `egg`
  (up to 1.35×) and, for two-phase A\* and UCS, on `flexc` (about 1.15×), but these two are about
  10% slower on `lean-egg`.
- **2.2 Self-loops.** An e-node with its own e-class as a child can never be part of a tree, so it
  can be skipped. Originally, the extra lookups slowed most suites, notably `rover`, although `egg`
  got 40% faster. Re-measured, it is now a small win: 1–2% faster in total (within noise) and 4–6%
  in the geometric mean, with `egg` 1.4–1.6× and `diospyros` 1.25–1.3× faster, and `babble` and
  `eggcc-bril` slightly slower.
- **2.3 Dominated assignments.** Skip queueing an assignment if a cheaper one for the same e-class
  is already queued. The extra per-e-class field cost more than it saved. Not re-measured.
- **2.4 Sibling-aware visits (interleaved only).** When a visit is popped, add the costs of
  already-resolved sibling e-classes to its merit. The tightened merit must not be passed straight to
  the children: the visit has to be re-queued at the higher merit, otherwise a cheaper path to an
  unresolved child can be missed. Re-queueing bounds the extra work by the e-node's arity. Overall it
  was about 7% slower, and up to a third slower on some suites. Not re-measured.
- **2.5 Tie-breaking (interleaved only).** Prefer assignments over visits at equal merit. The bucket
  queue's last-in, first-out order already gives a similar effect. Re-measured, it is still about 5%
  slower, and only `egg` gets faster.

## 3. Tried and dropped: data structures

- **3.1 Dense arrays for per-node state.** Replacing the node-index hash map with an array was
  about 10% faster when most of the e-graph is explored. But allocating an array the size of the
  whole e-graph costs time proportional to the whole e-graph on every extraction, even when A\*
  explores only a small part of it (`flexc` about 28% slower, `egg` about 45% slower). This was
  measured when e-nodes were still looked up by string id. Re-measured on the indexed e-graph, dense
  arrays are faster on every suite, including `flexc` and `egg`, and are now used (#1.5).
- **3.2 Building the result at the end.** Store the winning e-node per e-class and fill
  `ExtractionResult.choices` by walking from the root after the search. This saves inserts for
  e-classes that are not in the result. Originally, the final walk hashed a string per edge and was
  slower overall. Re-measured, it is 1–3% faster for A\* and UCS, which is within noise and not worth
  the extra code.
- **3.3 Small parent lists without allocation.** An `Empty | One(u32) | Many(Vec<u32>)` enum
  avoids allocating one-element vectors. This was a real win on small graphs (`constructed`,
  `impress`) but slightly slower in total and about 30 extra lines per file. It is easy to re-add if
  small graphs matter. Not re-measured.
- **3.4 `entry` API for `eqc_state`.** Neutral. Not re-measured.
- **3.5 Batching same-cost e-nodes (two-phase only).** Push one queue entry for an e-class whose
  branch e-nodes all have the same cost, instead of one per e-node. Originally, popping a batch
  hashed its e-nodes' ids again. Re-measured, it is still about 4% slower.
- **3.6 Building the leaf heap in one go** and **3.7 a 4-ary heap** became moot when the binary heap
  was replaced by the bucket queue.

## Open ideas

- **Adopting #2.2 (self-loops):** a few lines per extractor, with large gains on small suites
  (`egg`, `diospyros`) and a total effect within noise.
- **Re-measuring the rest** of the dropped ideas (#2.3, #2.4, #3.3) on the current code.
- **Re-measuring the comparisons** between the extractors (in the sections on the indexed e-graph,
  `egg-worklist`, `prio-queue` and the `-no-parents` variants) after #1.5.
- **Why `egg-worklist` got slower on `constructed`** with the indexed e-graph. It is not the
  duplicate parent entries (deduplicating them recovered only a fraction), and not memory layout
  (`constructed`'s e-nodes are already grouped by e-class).

## How the numbers were measured

All figures are rounded, and they are only meant to show how large each effect was.

The original figures for the individual A\* and UCS optimizations come from an ablation study on
Linux using `scripts/benchmode.py` (fixed CPU frequency, isolated core), taking the median of three
runs per file over all suites. Each variant was compared with the original implementation on its
own. The kept set was then checked by leaving out one optimization at a time. Every variant produced
the same optimal costs. The baseline those numbers are relative to no longer exists, and the data
set still contained duplicate files that have since been removed, so these figures are not current
measurements.

The figures for `egg-worklist`, `prio-queue`, the `-no-parents` variants, the indexed e-graph and
the re-measured ideas are newer (December 2026). They were measured on a Mac, not under `benchmode.py`, as the median of three runs, with each
root of an e-graph extracted separately as in our comparison runs. The versions being compared
alternated file by file. Single repetitions vary by 2–3% in total time, so differences of that size
are noise. The current ratios between the four extractors come from a single such run.

The figures for #1.5, the re-measured #3.1 and the `egg-worklist` result change (December 2026)
were measured on Linux, not under `benchmode.py`, as the best of three runs per file over all
suites, with each root extracted separately. The old and new versions alternated file by file.
