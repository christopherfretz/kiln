// Mangling differential (WP-3710, spec/types.md §5.3):
// Dependent CTAD placeholders in `decltype(A(t))`, `decltype(K(t))`,
// `decltype(A{t})`, `decltype(K{t})`, `decltype(new A(t))`,
// `decltype(new K(t))`, alias templates, qualified names, `abi_tag`
// templates, and repeated template substitutions in a single signature.
namespace ns {
template <class T> struct A { A(T); };
template <class T> struct B { B(T); };
template <class T> struct [[gnu::abi_tag("t")]] Tagged { Tagged(T); };
} // namespace ns
using ns::A;
template <class T> struct K { K(T); };
template <class T> using Al = ns::A<T>;

template <class T> auto m_cast(T t) -> decltype(A(t)) { return A(t); }
template <class T> auto m_cast(T t) -> decltype(K(t)) { return K(t); }

template <class T> auto m_list(T t) -> decltype(A{t}) { return A{t}; }
template <class T> auto m_list(T t) -> decltype(K{t}) { return K{t}; }

template <class T> auto m_alias(T t) -> decltype(Al(t)) { return Al(t); }

template <class T> auto m_new(T t) -> decltype(new A(t)) { return new A(t); }
template <class T> auto m_new(T t) -> decltype(new K(t)) { return new K(t); }

template <class T>
auto m_new_subs(T t)
    -> decltype(new ns::A(t), new ns::B(t), new ns::B(t), new ns::A(t)) {
  return new ns::A(t);
}

template <class T>
auto m_new_tagged(T t) -> decltype(new ns::Tagged(t)) {
  return new ns::Tagged(t);
}

void use() {
  A<int> (*p1)(int) = &m_cast<int>;
  K<int> (*p2)(int) = &m_cast<int>;
  A<int> (*p3)(int) = &m_list<int>;
  K<int> (*p4)(int) = &m_list<int>;
  (void)p1;
  (void)p2;
  (void)p3;
  (void)p4;
  (void)m_alias(1);
  A<int> *(*p5)(int) = &m_new<int>;
  K<int> *(*p6)(int) = &m_new<int>;
  (void)p5;
  (void)p6;
  (void)m_new_subs(1);
  (void)m_new_tagged(1);
}
