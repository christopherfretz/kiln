# WP-5683 and WP-5584: the object of a structured binding whose `get` returns a value

`const auto &[a, b] = t;`, where `get<1>` returns `1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0`
(CWG 3135). x86_64, the same at levels 22 and 19. `binding-run.cpp`: the value of `b` at run time.

| | `b` at -O0, -O2 | `constexpr int k = b;` | `static_assert(b == 5000)` | `__builtin_constant_p(b)` |
|---|---|---|---|---|
| clang 22, 19 | 5000, 5000 | rejected | rejected | 0 |
| main 391fc8439 | 1000, 1000 | rejected | rejected | 1 |
| WP-5584 (ad27657cc) | 1000, 1000 | **accepted** | rejected (1000) | 1 |
| WP-5804 (ad27657cc plus its own change, which already settles after `set_binding`) | 1000, 1000 | **accepted** | rejected (1000) | 1 |
| WP-5683 at 8e7436c2f, not landed | 5000, **crash** | **accepted** | **accepted** | 1 |

So moving `settle_static_init(hv)` below `set_binding` in `struct_bind.rs` is not enough by itself.
