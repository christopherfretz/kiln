# Order of variable template instantiations in `llvm.global_ctors`

- `red.cpp`: the smallest program. `-std=c++20 -w -S -emit-llvm`: kiln (22 and 19) lists `vt<short*>`, `vt<long>`; clang++-22 and clang++-19 list `vt<long>`, `vt<short*>`.
- `gen.py A B`: writes the units of seeds A to B-1 into `g/` (make the directory first). Seeds 0 to 399 give 392 valid units; the other 8 repeat an explicit instantiation.
- Comparison: the entries of `@llvm.global_ctors`, each as priority and comdat key, function names left out.
- Result on main 391fc8439, x86_64, 2026-12-23: 14 of 392 units have another order than clang, at both levels. The cause has not been looked for.
