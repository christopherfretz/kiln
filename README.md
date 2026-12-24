A friend declaration does not find an earlier block-scope declaration of the same function.

```
void f() { extern __attribute__((cold)) int probe(int); }
struct S { friend int probe(int); };
```
clang 19 and 22 give the friend the block-scope declaration as its previous declaration (one chain, the
attribute is inherited); kiln makes two entities. Block then namespace scope, block then block, and
friend then block do link; only block then friend does not.

The program here shows an effect: `before.cpp` and `after.cpp` differ only in a namespace name. In
`after.cpp` the call of `touch` tries `acme::touch(const K<int> &)`, which completes `K<int>` and
instantiates `go`, whose block-scope declaration says that `probe` is `const`. clang 19 and 22 at -O2:
before 7, after 50; g++ 13 / 14: 50 and 50. `twin/` is the same without the attribute.
Run: `bash run.sh clang++-19 clang++-22 g++-13 g++-14`. Measured values: `values.txt`.
