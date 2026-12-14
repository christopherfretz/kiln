//@ expect: run
//@ std: c++20
//@ xfail(gcc): GCC 16.1 rejects explicit specializations in class scope

namespace class_specialization {
template <class T> struct C {
  static int s;
  template <int &> struct R { enum { value = 0 }; };
  template <> struct R<s> { enum { value = 1 }; };
};
template <class T> int C<T>::s;

bool check() {
  return C<int>::R<C<int>::s>::value == 1 &&
         C<long>::R<C<long>::s>::value == 1 &&
         C<int>::R<C<long>::s>::value == 0;
}
}

namespace function_specialization {
template <class T> struct C {
  static int s;
  template <int &> static int get() { return 0; }
  template <int &> static int get(int) { return 2; }
  template <int &> static int get(long) { return 3; }
  template <> int get<s>() { return 1; }
  template <> int get<s>(long) { return 4; }
};
template <class T> int C<T>::s;

bool check() {
  return C<int>::get<C<int>::s>() == 1 &&
         C<long>::get<C<long>::s>() == 1 &&
         C<int>::get<C<long>::s>() == 0 &&
         C<int>::get<C<int>::s>(0) == 2 &&
         C<int>::get<C<long>::s>(0L) == 3 &&
         C<int>::get<C<int>::s>(0L) == 4;
}
}

namespace variable_specialization {
template <class T> struct C {
  static int s;
  template <int &> static constexpr int v = 0;
  template <> constexpr int v<s> = 1;
};
template <class T> int C<T>::s;

bool check() {
  return C<int>::v<C<int>::s> == 1 && C<long>::v<C<long>::s> == 1 &&
         C<int>::v<C<long>::s> == 0;
}
}

namespace class_friend {
template <int &> struct R;
template <class T> struct C {
  static int s;
  friend struct R<s>;
private:
  int secret = sizeof(T);
};
template <class T> int C<T>::s;
template <int &ref> struct R {
  template <class T> static int get(const C<T> &c) { return c.secret; }
};

bool check() {
  return R<C<int>::s>::get(C<int>()) == sizeof(int) &&
         R<C<long>::s>::get(C<long>()) == sizeof(long);
}
}

namespace function_friend {
template <class T, int &ref> int peek();
template <class T> struct C {
  static int s;
  friend int peek<T, s>();
private:
  int secret = sizeof(T);
};
template <class T> int C<T>::s;
template <class T, int &ref> int peek() { return C<T>().secret; }

// Keep the exact reviewer route: no dependent type argument in the list.
template <int &ref> int peek_int();
template <class T> struct D {
  static int s;
  friend int peek_int<s>();
private:
  int secret = 7;
};
template <class T> int D<T>::s;
template <int &ref> int peek_int() { return D<int>().secret; }

bool check() {
  return peek<int, C<int>::s>() == sizeof(int) &&
         peek<long, C<long>::s>() == sizeof(long) && peek_int<D<int>::s>() == 7;
}
}

namespace elaborated_type {
template <int &ref> struct R { int *ptr = &ref; };
template <class T> struct C {
  static int s;
  struct R<s> *value = nullptr;
};
template <class T> int C<T>::s;

bool check() {
  R<C<int>::s> x;
  R<C<long>::s> y;
  C<int> a{&x};
  C<long> b{&y};
  return a.value->ptr == &C<int>::s && b.value->ptr == &C<long>::s;
}
}

namespace partial_specialization {
template <class T> struct C {
  static int s;
  template <int &, class> struct R { int value = 0; };
  template <class U> struct R<s, U> { int value = 1; };
};
template <class T> int C<T>::s;

bool check() {
  return C<int>::R<C<int>::s, char>{}.value == 1 &&
         C<long>::R<C<long>::s, char>{}.value == 1 &&
         C<int>::R<C<long>::s, char>{}.value == 0;
}
}

int main() {
  if (!class_specialization::check()) return 1;
  if (!function_specialization::check()) return 2;
  if (!variable_specialization::check()) return 3;
  if (!class_friend::check()) return 4;
  if (!function_friend::check()) return 5;
  if (!elaborated_type::check()) return 6;
  if (!partial_specialization::check()) return 7;
}
