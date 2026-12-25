// [temp.point]/1, [module.context]/1, [basic.link]/14: an instantiation the
// module's unit requires is in the context of that unit, where its functions with
// internal linkage are found. An importer, which makes the instantiation again,
// finds them too (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: sfi=Inputs/static-function-in-instantiation.cppm
import sfi;

int main() { return in(0) + in(1) + in(2) - 3; }
