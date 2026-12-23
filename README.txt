Reduced programs for three packages. Reduced from real code; each program is
complete. Answers were measured with clang++-19, clang++-22, g++ 14 and a
kiln++ release build of main ca34cfe35 (aarch64 host).

wp5557/   defaulted comparison of a local class in a function template.
          table.txt: -fsyntax-only at C++20 / C++23, ok or REJ per compiler.
wp5606/   a constexpr callee declared before and defined after its use in
          the initializer of a local variable. before/ and after/ are one
          program with the function body moved; sc/ = `static const int`,
          au/ = automatic `const int`. forms/table.txt lists the exit code
          of each single-file form (columns: clang++-19, clang++-22, g++,
          kiln++). The static / thread_local forms belong to WP-5584, the
          automatic const forms to WP-5606.
wp5599/partA/  narrowing check in a braced-init-list inside an unevaluated
          operand; out.txt = kiln's records for the first program.
wp5599/partB/  an unevaluated mention of a const variable whose initializer
          must not be instantiated.
