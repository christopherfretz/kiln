// [temp.point]/1: importing a module whose private module fragment instantiates
// a template with a class it defines is enough to make the instantiations again
// (WP-6408).
//@ expect: compile-ok
//@ std: c++20
//@ module: pvfi=Inputs/friend-class-instantiated.cppm
import pvfi;
int main() {}
