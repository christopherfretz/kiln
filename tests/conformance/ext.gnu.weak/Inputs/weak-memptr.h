struct S {
  void a() __attribute__((weak));
  void b();
  void wi() __attribute__((weak_import));
  virtual void v() __attribute__((weak));
};

template <class T> struct E {
  void m() __attribute__((weak));
  void wi() __attribute__((weak_import));
};
template <class T> void E<T>::m() {}
extern template struct E<int>;

void call_weak(S s) {
  if (&S::a) s.a();
}

void call_strong(S s) {
  if (&S::b) s.b();
}

void call_wi(S s) {
  if (&S::wi) s.wi();
}

void call_ext_tmpl(E<int> e) {
  if (&E<int>::m) e.m();
  if (&E<int>::wi) e.wi();
}

bool g_weak = &S::a != nullptr;
bool g_weak_eq = &S::a == nullptr;
bool g_strong = &S::b != nullptr;
bool g_wi = &S::wi != nullptr;
bool g_ext_m = &E<int>::m != nullptr;
bool g_ext_wi = &E<int>::wi != nullptr;
bool g_virt_weak = &S::v != nullptr;

bool fn_cmp() { return &S::a != nullptr; }
bool fn_bool() { return &S::a; }
