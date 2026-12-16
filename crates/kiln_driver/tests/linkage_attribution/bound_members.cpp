template<class T> inline constexpr bool enabled = true;
template<class T> struct Holder {
  void function() requires enabled<T> {}
  Holder() requires (enabled<T>) {}
};
Holder<int> holder;
template<class T> struct Good { int base() const; };
template<class T> struct Ambig { int base() const; int base(int) const; };
template<class T> struct Parent { int base() const; };
template<class T> struct Child : Parent<T> {};
template<class T> bool inspect(const T& a, const T& b)
  requires requires { a.base() == b.base(); } { return true; }
bool use() {
  holder.function();
  return inspect(Good<int>{}, Good<int>{})
      && inspect(Ambig<int>{}, Ambig<int>{})
      && inspect(Child<int>{}, Child<int>{});
}
template<class T> struct Local {
  void f() requires requires(T t) { t.base(); } {}
};
Local<Good<int>> local;
namespace legacy { int value() { return 1; } }
