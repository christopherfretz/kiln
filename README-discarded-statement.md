WP-5916: an importer that reads a declaration image starts variables that are named only in a discarded statement.

m.cppm      kk() names gd(2u) and vd(short(1)) only inside `if constexpr (false)`; their default arguments name X<unsigned>::m and var<2>
use.cpp     imports m and names nothing of it but `len`
textual.cpp the same declarations and the same use without a module

  kiln++ -std=c++20 -fclang-compat=22 -fkiln-bmi-image -v --precompile m.cppm -o m.pcm     (says "with a declaration image of 60 ...")
  kiln++ -std=c++20 -fclang-compat=22 -fkiln-bmi-image -v -fmodule-file=m=m.pcm -S -emit-llvm -O0 use.cpp -o use.ll   (says "imported 'm' from its declaration image")
  grep global_var_init use.ll

Level 22: initialized with the image: X<int>, X<unsigned>, X<long>, var<1>, var<2>.
Expected (clang 22 on textual.cpp; kiln with WP-5852 on textual.cpp and on an ordinary module import): X<int>, X<long>, var<1>.
main (27ffcc88e) and WP-5852 do the same with the image. main alone also starts the five in the textual program (that part is WP-5852).
Level 19: all five are right, as clang 19. The option is hidden and off by default.
