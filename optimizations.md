# Engineering of the Compared Extractors

We compare `egg-worklist` (egg's extractor), uniform cost search and the two A\* extractors. To make
the comparison measure the algorithms rather than how carefully each one was written, they share the
same implementation-level optimizations wherever the algorithm allows. This note records what is in
the code and why, what was tried and dropped, and what is still open.

The A\* extractors (`a_star_interleaved.rs`, `a_star_two_phase.rs`) and uniform cost search
(`uniform_cost_search.rs`) share all of the optimizations in the first sections. `egg-worklist`
(`egg_worklist.rs`) gets those that fit its algorithm; see its own section.

None of the kept optimizations changes what the extractors compute. A\* and UCS resolve the same
e-classes the plain algorithms would, and `egg-worklist` makes the same choices as egg. Only the
bucket queue (#4.4) changes the order among equal-cost entries.

The labels (`#2.1`, ...) come from the original ablation study and are referenced from code
comments. The full study, with per-suite tables, is in git history:
`git show f686989:a_star_optimizations.md`.

## Where the time goes

`egraph-serialize` stores e-nodes in an `IndexMap<NodeId, Node>` keyed by strings and hashed with
SipHash. Every `egraph[node]` or `egraph.nid_to_cid(node)` hashes a string. In the original code, a
single branch e-node caused around ten such lookups over its lifetime. Most of the gains below come
from avoiding these lookups and from not allocating per e-node.

## What the A\* and UCS extractors do

### Dense node indices (#3.1)

Each e-node is looked up once with `egraph.nodes.get_full(..)`. From then on, it is referred to by
its `u32` position in the `IndexMap`, and `get_index(..)` is a plain array access. Queue entries,
parent lists and delay counters all store these indices. This was by far the biggest win: it roughly
halved the runtime.

Maps keyed by node index are still hash maps rather than arrays, so that an extraction only pays
for the part of the e-graph it explores (see #3.1b).

### Delay counters instead of child sets (#2.1)

A branch e-node counts its unresolved child *occurrences*, not its distinct child e-classes, and is
registered as a parent once per occurrence. For `mul(x, x)`, the counter starts at 2 and resolving
`x` decrements it twice. This avoids allocating a hash set per e-node to deduplicate children. When
the counter reaches 0, the e-node's cost is computed once with `common::node_cost`. It made every
suite faster, by about 10% overall.

The first version summed child costs incrementally as they resolved. That is slightly cheaper, but it
adds the costs in resolution order rather than child order, which can change the last bit of a
float, and it only works for additive cost functions. The counter-plus-`node_cost` version supports
any cost function.

### Cost carried in the queue entry (#2.2)

A ready e-node's bottom-up cost travels with its queue entry (for example
`Action::Assign(node, cost)`), so there is no separate map to write and read it back from. The cost
must not be recovered as `merit - td_cost`: floating-point subtraction loses precision when
`td_cost` is much larger than the bottom-up cost. The win was modest (5–9%).

### Bucket queue (#4.4)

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

## What `egg-worklist` does

`egg-worklist` reproduces the extractor on egg's `main` branch. It is a FIFO worklist of e-classes,
and popping an e-class re-evaluates all of its e-nodes. Its engineering must not change egg's
algorithm: it queues the same e-classes in the same order and picks the same e-nodes as a direct
port. This was checked on every e-class of every data file.

That rules out #2.1, #2.2 and #4.4, which are part of how Dijkstra-style extraction works: an e-node
waits for all of its children, and e-classes are resolved cheapest first. What it does instead:

- **Dense indices, including for e-classes.** As in #3.1, e-nodes are referred to by index. On top
  of that, each e-node's child e-classes are stored as class indices, computed once up front, and
  costs are kept in an array indexed by e-class. This matters more here than for A\* and UCS: they
  compute an e-node's cost once, while `egg-worklist` re-evaluates it every time its e-class is
  popped, and a direct port hashed every child's string id on each re-evaluation. It also matches
  egg more closely, since egg's e-nodes refer to their child e-classes by id, whereas the serialized
  format refers to child e-nodes.
- **Choices filled in at the end.** The chosen e-node of each e-class is kept in an array, and
  `ExtractionResult.choices` is filled once at the end instead of on every improvement (each insert
  hashes a string). Unlike #2.3, this needs no walk over the result, just one insert per e-class.
- **Less bookkeeping.** Each parent e-class is listed once per child e-class, and "already queued" is
  a flag per e-class instead of a hash set. Duplicate parent entries would only ever be skipped as
  already queued, so this does not change the queue order.

Arrays the size of the e-graph are fine here, unlike in #3.1b: the worklist starts with every
e-class, so `egg-worklist` touches the whole e-graph anyway.

Together, this made `egg-worklist` about 4× faster in total (from 2.3× on `babble` to about 5× on
`flexc` and `herbie`). That changes the comparison considerably. On the main suites, A\* and UCS went
from about 21× faster than `egg-worklist` in total to about 5.5×. Interleaved A\* is still far
ahead on `flexc`, `babble` and `herbie`, but it is now slower than `egg-worklist` on `egg`, `rover`,
`tensat` and `impress`.

## What was tried and dropped

### Search-space pruning

Each of these preserves optimality, but the bookkeeping cost more than the pruning saved.

- **Dominated e-nodes (#1.1).** All leaves of an e-class have the same top-down cost, so only the
  cheapest leaf matters. A branch e-node whose own cost is at least that of the cheapest leaf can
  never beat it (assuming non-negative, additive costs). Finding them needs a second pass over each
  e-class' e-nodes, which made both A\* extractors about 6% slower.
- **Self-loops (#1.2).** An e-node with its own e-class as a child can never be part of a tree, so it
  can be skipped. This made `egg` 40% faster, but the extra checks slowed other suites, notably
  `rover`.
- **Dominated assignments (#1.3).** Skip queueing an assignment if a cheaper one for the same e-class
  is already queued. The extra per-e-class field cost more than it saved.
- **Sibling-aware visits (#1.4, interleaved only).** When a visit is popped, add the costs of
  already-resolved sibling e-classes to its merit. The tightened merit must not be passed straight to
  the children: the visit has to be re-queued at the higher merit, otherwise a cheaper path to an
  unresolved child can be missed. Re-queueing bounds the extra work by the e-node's arity. Overall it
  was about 7% slower, and up to a third slower on some suites.
- **Tie-breaking (#1.5, interleaved only).** Prefer assignments over visits at equal merit. This
  helped `egg` and hurt the rest. The bucket queue's last-in, first-out order now gives a similar
  effect for free.

**Caveat:** #1.2–#1.5 were only measured against the original code, before #3.1, when string hashing
dominated the runtime. Their overhead might pay off on the current code; this has not been
re-measured. (#1.1 was re-measured on the current code and was still slower.)

### Data structures

- **Dense arrays for per-node state (#3.1b).** Replacing the node-index hash map with an array was
  about 10% faster when most of the e-graph is explored. But allocating an array the size of the
  whole e-graph costs time proportional to the whole e-graph on every extraction, even when A\*
  explores only a small part of it (`flexc` about 28% slower, `egg` about 45% slower). The rule
  that follows: per-extraction state must stay proportional to what is explored, since that is
  where A\*'s advantage comes from.
- **Building the result at the end (#2.3).** Store the winning e-node per e-class and fill
  `ExtractionResult.choices` by walking from the root after the search. This saved inserts for
  e-classes that are not in the result, but the final walk hashes a string per edge, so it was
  slower overall.
- **Small parent lists without allocation (#2.5).** An `Empty | One(u32) | Many(Vec<u32>)` enum
  avoids allocating one-element vectors. This was a real win on small graphs (`constructed`,
  `impress`) but slightly slower in total and about 30 extra lines per file. It is easy to re-add if
  small graphs matter.
- **Minor tweaks.** Using the `entry` API for `eqc_state` (#2.4) was neutral. Grouping same-cost
  e-nodes into one queue entry in two-phase A\* (#4.2) became slower once #3.1 was in, because
  popping a group hashes its e-nodes again. Building the leaf heap in one go (#4.1) and a 4-ary heap
  (#4.3) became moot when the binary heap was replaced by the bucket queue.

## Open ideas

- **Remembering child e-classes in A\* and UCS.** When an e-node is visited, each child's e-class is
  looked up by the child's string id (`nid_to_cid`). When the e-node's cost is computed later,
  `node_cost` looks up every child's e-class again. Storing the child e-classes at the visit, in
  storage proportional to the visited e-nodes, would save one string-hashing lookup per child.
  `egg-worklist` no longer pays for this, so it is the remaining engineering difference between them.
- **Integer class keys for A\* and UCS** probably don't pay off. `eqc_state` is a
  `FxHashMap<&ClassId, _>`, which hashes the class-id string on every access. But finding a child's
  class index takes a second string-hashing lookup (`classes().get_index_of`) on top of
  `nid_to_cid`. `egg-worklist` avoids it only with a table built over the whole e-graph, which A\*
  and UCS can't afford (#3.1b).
- **Re-measuring #1.2 and #1.5** on the current code, since both had large wins on `egg`.

## How the numbers were measured

All figures are rounded, and they are only meant to show how large each effect was.

The figures for A\* and UCS come from an ablation study on Linux using `scripts/benchmode.py` (fixed
CPU frequency, isolated core), taking the median of three runs per file over all suites. Each
variant was compared with the original implementation on its own. The kept set was then checked by
leaving out one optimization at a time. Every variant produced the same optimal costs. The baseline
those numbers are relative to no longer exists, and the data set still contained duplicate files
that have since been removed, so these figures are not current measurements.

The figures for `egg-worklist` are newer (December 2026). They were measured on a Mac, not under
`benchmode.py`, as the median of three runs, with each root of an e-graph extracted separately as in
our comparison runs. The comparison with A\* and UCS combines them with A\* and UCS timings from an
earlier run on the same machine; the direct port's timings in the two runs agreed within 1%.
