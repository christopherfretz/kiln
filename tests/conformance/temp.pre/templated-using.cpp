// [temp.pre]/2, [dcl.attr.grammar], [namespace.udecl], [namespace.udir]/1,
// [class.mem.general]/1, [enum.udecl] (WP-4883, WP-4931): only an
// alias-declaration can be templated; at namespace scope a templated
// using-directive is rejected with `cannot template a using directive`, at
// class scope a templated using-directive is rejected first with
// `'using namespace' is not allowed in classes`, and a templated
// using-declaration or using-enum-declaration (attributed or unattributed,
// at namespace or class scope) is rejected with
// `cannot template a using declaration`, while valid alias templates and
// attributed alias templates behave as in clang 19 and clang 22.
//@ std: c++23
//@ verify
//@ args: -ferror-limit=0

enum class E { a };
namespace N { int x; int y; }
struct B { int m; int n; };
template<class T, class U> struct TB { int m; int n; };

// Namespace scope: unattributed non-alias templated `using`.
template<class T> using enum E; // expected-error {{cannot template a using declaration}}
template<class T> using namespace N; // expected-error {{cannot template a using directive}}
template<class T> using N::x; // expected-error {{cannot template a using declaration}}
template<class T> using N::x, N::y; // expected-error {{cannot template a using declaration}} expected-error {{expected unqualified-id}}

// Namespace scope: attributed non-alias templated `using`.
template<class T> [[]] using enum E; // expected-error {{cannot template a using declaration}}
template<class T> [[maybe_unused]] using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{cannot template a using declaration}}
template<class T> [[]] using namespace N; // expected-error {{cannot template a using directive}}
template<class T> [[nodiscard]] using namespace N; // expected-error {{cannot template a using directive}} expected-warning {{'nodiscard' attribute only applies to}}
template<class T> [[deprecated]] using namespace N; // expected-error {{cannot template a using directive}}
template<class T> alignas(4) using namespace N; // expected-error {{cannot template a using directive}} expected-error {{'alignas' attribute only applies to variables, data members and tag types}}
template<class T> [[]] using N::x; // expected-error {{cannot template a using declaration}}
template<class T> [[maybe_unused]] using N::x; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{cannot template a using declaration}}
template<class T> [[]] using N::x, N::y; // expected-error {{cannot template a using declaration}} expected-error {{expected unqualified-id}}
template<class T> [[maybe_unused]] using N::x, N::y; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{cannot template a using declaration}} expected-error {{expected unqualified-id}}
template<class T> alignas(4) using N::x; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{cannot template a using declaration}}

// Namespace scope: valid alias templates and attributed alias templates.
template<class T> using Good = T;
template<class T> using GoodPost [[maybe_unused]] = T;
template<class T> [[]] using BadAttr = T; // expected-error {{an attribute list cannot appear here}}
template<class T> [[maybe_unused]] using BadAttr2 = T; // expected-error {{an attribute list cannot appear here}}
template<class T> alignas(4) using BadAttr3 = T; // expected-error {{an attribute list cannot appear here}}

// Class scope: unattributed and attributed non-alias templated `using`.
struct D : B {
  template<class T> using B::m; // expected-error {{cannot template a using declaration}}
  template<class T> [[]] using B::m; // expected-error {{cannot template a using declaration}}
  template<class T> [[maybe_unused]] using B::m; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{cannot template a using declaration}}
  template<class T> using B::m, B::n; // expected-error {{cannot template a using declaration}} expected-error {{expected member name or ';' after declaration specifiers}}
  template<class T> [[]] using B::m, B::n; // expected-error {{cannot template a using declaration}} expected-error {{expected member name or ';' after declaration specifiers}}
  template<class T> using enum E; // expected-error {{cannot template a using declaration}}
  template<class T> [[]] using enum E; // expected-error {{cannot template a using declaration}}
  template<class T> [[maybe_unused]] using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{cannot template a using declaration}}
  template<class T> using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> [[]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> [[unknown_q]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}

  template<class T> using GoodM = T;
  template<class T> [[]] using BadAttrM = T; // expected-error {{an attribute list cannot appear here}}
};

// Class template scope with template-id qualifier containing a comma.
template<class T>
struct DT : TB<T, int> {
  template<class U> using TB<T, int>::m; // expected-error {{cannot template a using declaration}}
  template<class U> using TB<T, int>::m, TB<T, int>::n; // expected-error {{cannot template a using declaration}} expected-error {{expected member name or ';' after declaration specifiers}}
  template<class U> using GoodMT = U;
};

// Recovery: alias templates remain declared.
Good<int> g1;
GoodPost<int> g2;
BadAttr<int> b1;
D::GoodM<int> gm;
D::BadAttrM<int> bm;
DT<char>::GoodMT<int> gmt;
