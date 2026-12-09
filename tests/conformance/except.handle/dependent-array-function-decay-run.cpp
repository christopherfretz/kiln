// [dcl.array]/1, [except.handle]/2: an exception-declaration whose written
// type is a dependent array or function type decays to a pointer type after
// template instantiation, matching thrown pointers to the element or function
// type (named and unnamed handlers, dependent element type and dependent array
// bound).
//@ std: c++23
//@ expect: run
//@ strict-diags

struct Bounds {
  static constexpr int N = 3;
};

template <class T> int catch_arr_named(T* p) {
  try {
    throw p;
  } catch (T a[3]) {
    return a == p ? 0 : 1;
  }
  return 2;
}

template <class T> int catch_arr_unnamed(T* p) {
  try {
    throw p;
  } catch (T[3]) {
    return 0;
  }
  return 1;
}

template <class T> int catch_bound_named(int* p) {
  try {
    throw p;
  } catch (int a[T::N]) {
    return a == p ? 0 : 1;
  }
  return 2;
}

template <class T> int catch_bound_unnamed(int* p) {
  try {
    throw p;
  } catch (int[T::N]) {
    return 0;
  }
  return 1;
}

template <class T> int catch_fn_named(T (*fp)(T)) {
  try {
    throw fp;
  } catch (T fn(T)) {
    return fn == fp ? 0 : 1;
  }
  return 2;
}

template <class T> int catch_fn_unnamed(T (*fp)(T)) {
  try {
    throw fp;
  } catch (T(T)) {
    return 0;
  }
  return 1;
}

int inc(int x) { return x + 1; }

int main() {
  int x = 42;
  return catch_arr_named<int>(&x) + catch_arr_unnamed<int>(&x) +
         catch_bound_named<Bounds>(&x) + catch_bound_unnamed<Bounds>(&x) +
         catch_fn_named<int>(&inc) + catch_fn_unnamed<int>(&inc);
}
