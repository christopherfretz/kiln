// [temp.point]/1: a class of the private module fragment with friend operators
// in containers of the standard library, whose templates the global module
// fragment includes (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: pvfs=Inputs/friend-class-std.cppm
import pvfs;

int main() { return map_size() == 2 && set_size() == 2 && list_size() == 1 && printed() == 1 ? 0 : 1; }
