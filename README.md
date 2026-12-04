# Extraction Gym

A suite of benchmarks to test e-graph extraction algorithms.

Add your algorithm in `src/extract` and then add a line in `src/main.rs`.
An extractor implements the `Extractor` trait, which works on an `EGraph`: the input e-graph
with e-classes and e-nodes referred to by integer indices instead of string ids, built before
extraction is timed (see `src/extract/egraph.rs`).
To run, type `make`.

````
make all
```

If you need to enable more features, do

```
make FEATURES=my-feature,my-other-feature
```

## Benchmarks

To run the benchmarks with repitition in single root mode with warmup (recommended!)

````
make clean && make bench SINGLE_ROOT=1 BENCH_ARGS="--runs 5 --warmup 1"
```

## Data

Please add data! It's just a JSON! See the `data/` directory for examples.

Make sure all root eclass ids are canonical!

Go check out the [egraph-serialize](https://github.com/egraphs-good/egraph-serialize) repo to see how to make the format!
