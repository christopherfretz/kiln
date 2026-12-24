// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// members of a class template ([over.match.best.general]/2.6, [class.dtor]/4).
// Clang 19 forms no normal form here,
// or no atom of it names the parameter: the value is 1, never 2.
//@ std: c++20
//@ expect: run
//@ requires: clang<22
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_member {
template<class T> struct M { static int q(int);
static int q(int) requires (NxU<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(M<W>::q(1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_member {
template<class T> struct M { static int q(int);
static int q(int) requires (NxN<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(M<W>::q(1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_member_one {
template<class T> struct M { static int q(int) requires (NxU<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(M<W>::q(1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_member_one {
template<class T> struct M { static int q(int) requires (NxN<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(M<W>::q(1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_member_perfect {
template<class T> struct M { static int q(int);
static int q(int) requires (NxU<Z, T> || V<T>);
template<class U> static int q(U);
};
template<class W> auto p(int) -> decltype(M<W>::q(1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_member_perfect {
template<class T> struct M { static int q(int);
static int q(int) requires (NxN<Z, T> || V<T>);
template<class U> static int q(U);
};
template<class W> auto p(int) -> decltype(M<W>::q(1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_ctor {
template<class T> struct M { M(int);
M(int) requires (NxU<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(M<W>(1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_ctor {
template<class T> struct M { M(int);
M(int) requires (NxN<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(M<W>(1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_conversion {
template<class T> struct M { operator int();
operator int() requires (NxU<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(int(M<W>()), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_conversion {
template<class T> struct M { operator int();
operator int() requires (NxN<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(int(M<W>()), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_operator {
template<class T> struct M { int operator+(int);
int operator+(int) requires (NxU<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(M<W>() + 1, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_operator {
template<class T> struct M { int operator+(int);
int operator+(int) requires (NxN<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(M<W>() + 1, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_default_ctor {
template<class T> struct M { M() = default;
M() requires (NxU<Z, T> || V<T>) = default;
};
template<class W> auto p(int) -> decltype(M<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_default_ctor {
template<class T> struct M { M() = default;
M() requires (NxN<Z, T> || V<T>) = default;
};
template<class W> auto p(int) -> decltype(M<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_copy_ctor {
template<class T> struct M { M() = default;
M(const M&) = default;
M(const M&) requires (NxU<Z, T> || V<T>) = default;
};
template<class W> auto p(int) -> decltype(__is_trivially_copyable(M<W>), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_copy_ctor {
template<class T> struct M { M() = default;
M(const M&) = default;
M(const M&) requires (NxN<Z, T> || V<T>) = default;
};
template<class W> auto p(int) -> decltype(__is_trivially_copyable(M<W>), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_destructor {
template<class T> struct M { ~M();
~M() requires (NxU<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(M<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_destructor {
template<class T> struct M { ~M();
~M() requires (NxN<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(M<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_member {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> struct M { static int q(int) requires Ok<T>;
static int q(int) requires (Ok<T> && (NxU<Z, T> || V<T>));
};
template<class W> auto p(int) -> decltype(M<W>::q(1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_default_ctor {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> struct M { M() requires Ok<T> = default;
M() requires (Ok<T> && (NxU<Z, T> || V<T>)) = default;
};
template<class W> auto p(int) -> decltype(M<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
int main() {
  int bad = 0;
  bad += U_member::n != 1;
  bad += N_member::n != 1;
  bad += U_member_one::n != 1;
  bad += N_member_one::n != 1;
  bad += U_member_perfect::n != 1;
  bad += N_member_perfect::n != 1;
  bad += U_ctor::n != 1;
  bad += N_ctor::n != 1;
  bad += U_conversion::n != 1;
  bad += N_conversion::n != 1;
  bad += U_operator::n != 1;
  bad += N_operator::n != 1;
  bad += U_default_ctor::n != 1;
  bad += N_default_ctor::n != 1;
  bad += U_copy_ctor::n != 1;
  bad += N_copy_ctor::n != 1;
  bad += U_destructor::n != 1;
  bad += N_destructor::n != 1;
  bad += U_b_member::n != 1;
  bad += U_b_default_ctor::n != 1;
  return bad;
}
