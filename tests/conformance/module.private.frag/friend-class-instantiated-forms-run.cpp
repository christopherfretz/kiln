// [temp.point]/1: each way in which the private module fragment can require an
// instantiation that calls a friend of its own class: member and defaulted
// functions, initializers, deduced return types, exception specifications,
// default arguments, lambdas, static and inline variables (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: pvff=Inputs/friend-class-instantiated-forms.cppm
import pvff;

int main() {
  for (int i = 0; i < 14; ++i)
    if (in(i) != 1) return i + 1;
}
