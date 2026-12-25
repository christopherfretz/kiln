// WP-6004: an `auto` variable template that is only named, in an unevaluated
// operand, a discarded statement, a default argument or a template that is
// never instantiated, is not started, also where the lambda in its
// initializer captures a value whose computation has an effect. g++ starts
// them.
//@ expect: run
//@ std: c++20
//@ stdout: main
extern "C" int printf(const char *, ...);
int start(int i) { return printf("%d ", i); }
template <int I> struct Started { int f = start(I); };

template <class T> auto in_decltype = [i = start(1)] { return i; };
using Type = decltype(in_decltype<int>);

template <class T> auto in_never_instantiated = [i = start(2)] { return i; };
template <class T> void never_instantiated(T) { (void)&in_never_instantiated<int>; }

template <class T> auto in_default_argument = [i = start(3)] { return i; };
void unused(const void *p = &in_default_argument<int>);

template <class T> auto in_requires = [s = Started<4>{}] { return 0; };
bool named = requires { in_requires<int>; };

template <class T> auto in_discarded = [s = Started<5>{}] { return 0; };
template <class T> void discards(T) {
  if constexpr (sizeof(T) == 1) (void)&in_discarded<int>;
}

int main() {
  discards(1);
  printf("main\n");
}
