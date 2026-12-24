# WP-5987: three programs, level 19 only (not for merging)

Seen on main 69eb598d4. No `-w` in any command.

1. `wrong-overload.cpp`: prints 2, right is 1.
   `KILN_LLVM_DIR=/usr/lib/llvm-19 kiln++ -fclang-compat=19 --target=x86_64-unknown-linux-gnu -std=c++20 wrong-overload.cpp -o w1.out && ./w1.out`
   Level 22, clang++-19 and clang++-22 (`-std=c++20`) print 1.
2. `rejected.cpp`: the same command (`-fsyntax-only` in place of `-o`) says "no matching function for call to 'f'".
   Level 22, clang++-19 and clang++-22 accept it.
3. `libcxx19-chrono-format.cpp`, with the headers of libc++ 19:
   `KILN_LLVM_DIR=/usr/lib/llvm-19 kiln++ -fclang-compat=19 --target=x86_64-unknown-linux-gnu -stdlib=libc++ -std=c++20 -fsyntax-only libcxx19-chrono-format.cpp`
   says "no matching function for call to '__convert_to_tm'" at `__chrono/convert_to_tm.h:88:18`.
   `clang++-19 -stdlib=libc++ -std=c++20 -fsyntax-only` accepts it, and so does level 22 with the same headers.
