kiln main 391fc8439, x86_64, libstdc++ 14.

ebo.cpp: `kiln++ -std=c++20 -fclang-compat=22 -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs ebo.cpp`: exit 1, three `kiln internal check failed (written-reference ranges)`; the same with 19 and with C++17. Without `-fkiln-dump-written-refs`: exit 0.

e.cpp: `kiln++ -std=c++20 -I inc e.cpp` against `kiln++ -std=c++20 -isystem inc e.cpp`; the exit status is 7 for a run-time initializer, 6 for a constant one.
