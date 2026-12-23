All with `-std=c++20`, no other flag; kiln at `-fclang-compat=22` and `=19` (same answers).

| program | kiln main 391fc8439 | kiln, WP-5792 in progress | clang 22, 19 | g++ 13, 14, 16.1 |
|---|---|---|---|---|
| late-local.cpp | rejected: member access into incomplete type 'L' | rejected, same | 1 | 1 |
| original.cpp (`l.legacy::Base::m()`) | 1 | 1 | 1 | 1 |
| respelled.cpp (`l.acme::Base::m()`) | 1 | 2 | 2 | 1 |
