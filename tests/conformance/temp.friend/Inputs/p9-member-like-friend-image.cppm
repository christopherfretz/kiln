export module mfi;
export template <class T, int N> concept S = sizeof(T) >= N;
export template <class T, class U> concept Same = sizeof(T) == sizeof(U);

export template <int N> struct Constant {
  template <S<N> T> friend int g(T, Constant) { return 1; }
};
export template <class U> struct Type {
  template <Same<U> T> friend int g(T, Type) { return 2; }
};
export inline Constant<1> constant;
export inline Type<int> type;

export int own();
