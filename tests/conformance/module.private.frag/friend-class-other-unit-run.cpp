// [module.reach]/3 excludes a private module fragment for other modules'
// units only: a unit of the same module finds the friend of a class that the
// fragment defines, as in clang. A module with a fragment shall have one unit,
// so the program is ill-formed, no diagnostic required
// ([module.private.frag]/1); this pins what kiln does with it (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: pvfo=Inputs/friend-class-other-unit.cppm
//@ unit: Inputs/friend-class-other-unit-impl.cpp
import pvfo;
int main() { return from_unit() == 1 ? 0 : 1; }
