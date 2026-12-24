// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// members of a class template ([over.match.best.general]/2.6, [class.dtor]/4).
// Clang 22 substitutes every concept argument when it
// checks or compares constraints: a hard error, never a substitution
// failure of the enclosing `p`, which would make the value 2.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang>=22
//@ args: -ferror-limit=0
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 64:33 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 72:33 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 79:62 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 86:62 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 94:33 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 103:33 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 112:22 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 120:22 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 128:30 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 136:30 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 144:34 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 152:34 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 160:19 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 168:19 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 177:27 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 186:27 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 194:20 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 202:20 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 211:43 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 220:43 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 229:29 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 238:29 note "while substituting into concept arguments here"
//@ diag: 61:59 error "no type named 'x' in 'Z'"
//@ diag: 246:33 note "while substituting into concept arguments here"
//@ diag: 61:121 error "no type named 'x' in 'Z'"
//@ diag: 254:33 note "while substituting into concept arguments here"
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
namespace N_b_member {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> struct M { static int q(int) requires Ok<T>;
static int q(int) requires (Ok<T> && (NxN<Z, T> || V<T>));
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
namespace N_b_default_ctor {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> struct M { M() requires Ok<T> = default;
M() requires (Ok<T> && (NxN<Z, T> || V<T>)) = default;
};
template<class W> auto p(int) -> decltype(M<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_addr_member {
template<class T> struct M { static int q(int);
static int q(int) requires (NxU<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(static_cast<int (*)(int)>(M<W>::q), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_addr_member {
template<class T> struct M { static int q(int);
static int q(int) requires (NxN<Z, T> || V<T>);
};
template<class W> auto p(int) -> decltype(static_cast<int (*)(int)>(M<W>::q), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
