export module mlf;
export template <class T, int N> concept S = sizeof(T) >= N;
export template <class T, class U> concept Same = sizeof(T) == sizeof(U);
export template <int N, class U> struct A {
  template <S<N> T> friend int head(T, A) { return 1; }
  template <class T> friend int trailing(T, A) requires S<T, N> { return 1; }
  template <Same<U> T> friend int type(T, A) { return 1; }
};
export using X = A<1, int>;
export inline X a;
export inline int friends() { return head(0, a) + trailing(0, a) + type(0, a); }
export int sum();
