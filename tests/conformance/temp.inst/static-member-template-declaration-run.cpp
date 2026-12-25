//@ expect: run
//@ std: c++20
// WP-6004: a template argument written in the declaration of a template names a
// static data member of a class template instance whose type its initializer
// gives. The base clause, an enumerator, an alias and the type of a member of a
// class template do not start it, and neither does what follows the parameters
// of a generic lambda. The same places outside a template do. Clang 19 treats a
// member template's specialization like the member, clang 22 starts it.
bool started[32];
struct E {
  int n;
  E(int i) : n(i) { started[i] = true; }
  ~E() {}
};
template <class U, int I> struct M { static inline auto v = U(I); };
template <class U> struct N { template <int I> static inline auto w = U(I); };
template <auto *> struct X { static constexpr bool ok = true; };

template <class T> struct Base : X<&M<E, 1>::v> {};
template <class T> struct Enumerator { enum { n = X<&M<E, 2>::v>::ok }; };
template <class T> struct Alias { using A = X<&M<E, 3>::v>; };
template <class T> struct Result { X<&M<E, 4>::v> f(); };
template <class T> struct Parameter { void f(X<&M<E, 5>::v>); };
template <class T> struct Field { X<&M<E, 6>::v> f; };
template <class T> struct Member { static X<&M<E, 7>::v> f; };
Base<int> base;
int enumerator = Enumerator<int>::n;
Alias<int> alias;
Result<int> result;
Parameter<int> parameter;
Field<int> field;
Member<int> member;
auto trailing = [](auto) -> X<&M<E, 8>::v> { return {}; };
auto exception = [](auto) noexcept(X<&M<E, 9>::v>::ok) {};
auto constraint = [](auto) requires(X<&M<E, 10>::v>::ok) {};

struct PlainBase : X<&M<E, 11>::v> {};
enum { plain_enumerator = X<&M<E, 12>::v>::ok };
using PlainAlias = X<&M<E, 13>::v>;
X<&M<E, 14>::v> plain_result();
struct PlainField { X<&M<E, 15>::v> f; };
auto lambda_parameter = [](auto, X<&M<E, 16>::v>) {};
auto plain_lambda = []() -> X<&M<E, 17>::v> { return {}; };

template <class T> struct TemplateBase : X<&N<E>::w<18>> {};
template <class T> struct TemplateResult { X<&N<E>::w<19>> f(); };
TemplateBase<int> template_base;
TemplateResult<int> template_result;
auto template_trailing = [](auto) -> X<&N<E>::w<20>> { return {}; };

int main() {
  for (int i = 1; i <= 10; ++i)
    if (started[i]) return i;
  for (int i = 11; i <= 17; ++i)
    if (!started[i]) return i;
  for (int i = 18; i <= 20; ++i)
    if (started[i] != (__clang_major__ >= 22)) return i;
}
