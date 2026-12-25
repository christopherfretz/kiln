// [module.interface]/2, [module.reach]/3: a function that the interface
// declares without `export` is not visible by name. The friend declaration
// stands in the private module fragment and not in an `export`, so the error
// does not speak of one (WP-6408).
//@ expect: compile-fail
//@ std: c++20
//@ module: pvfm=Inputs/friend-class-named.cppm
//@ diag: 10:22 error "use of undeclared identifier 'g'"
import pvfm;
int main() { return (g)(make()); }
