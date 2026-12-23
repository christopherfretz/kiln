template <class T> T dv();
struct S {}; struct G { int size; };
template <class T>
constexpr auto in(T *t) -> decltype([](auto *p) -> decltype(p->size) { return 0; }(t)) { return 1; }
constexpr char in(...) { return 0; }
// in's signature is formed between the two closures of this one.
template <class T>
constexpr auto out(T *t) -> decltype([](auto *p) { return 0; }(t), in(t), [](auto *p) -> decltype(p->nope) { return 0; }(t)) { return 1; }
constexpr int out(...) { return 0; }
constexpr int a = out((S *)nullptr), b = out((G *)nullptr), c = out((S *)nullptr), d = out((G *)nullptr);
constexpr int e = in((S *)nullptr) + in((G *)nullptr);
static_assert(a + b + c + d == 0 && e == 1);
