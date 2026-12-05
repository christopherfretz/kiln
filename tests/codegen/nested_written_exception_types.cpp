//@ args: -std=c++14 -Wno-c++17-extensions
// C++14 type identity discards exception specifications. Preserve the
// written type where a nested specification is instantiation-dependent.
template<class T> void b4(T, void (*)(void(*)() throw(T)) throw()) {}
template<class T> void b5(T, void (*)(void(*)() throw(T)) noexcept) {}
template<class T> void b6(T, void (*)(void(*)() noexcept(sizeof(T) > 1)) noexcept) {}

template<class F> struct W {};
template<bool B> void q1(W<void() noexcept(B)>) {}
template<class T> void q2(T, W<void() noexcept(sizeof(T) > 1)>) {}
template<class T> void q3(T, W<void(*)() noexcept(sizeof(T) > 1)>*) {}
template<class T> W<void() noexcept(sizeof(T) > 1)> q4(T) { return {}; }
template<class... Ts> void folded(W<void() noexcept((sizeof(Ts) + ...) > 2)>, Ts...) {}

// These specifications have known values but are instantiation-dependent.
template<class T> void known(T, W<void() noexcept(noexcept(sizeof(T)))>) {}
template<class T> auto known_result(T) -> void (*)() noexcept(noexcept(sizeof(T))) {
  return nullptr;
}

template<class X, class F> struct Dep {};
template<class T> void canonical(T, Dep<T, void() noexcept(sizeof(T) > 1)>) {}

void use() {
  b4<int>(0, nullptr); b5<int>(0, nullptr); b6<int>(0, nullptr);
  q1<true>({}); q2(0, {}); q3<int>(0, nullptr); q4(0);
  folded({}, 1, 2L);
  known(1, {}); known_result(1);
  canonical(0, {});
}
