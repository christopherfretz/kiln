// [temp.arg.general], [namespace.udecl]: substituting a member template's
// default template argument for an in-class use in the enclosing class
// template keeps a dependent `using typename T::In;` (`UnresolvedUsing`) type
// still dependent while the enclosing template level is retained, rather than
// failing substitution before the enclosing class is instantiated.
//@ expect: run
//@ strict-diags
//@ args: -std=c++20

template <class A, class B> struct is_same { static constexpr bool value = false; };
template <class A> struct is_same<A, A> { static constexpr bool value = true; };

struct Base {
  struct In {
    static constexpr int k = 7;
    using type = short;
    int a;
    int b;
  };
};

struct Base2 {
  struct In {
    static constexpr int k = 100;
    using type = long long;
    int a;
  };
};

template <class T> struct Box : T {
  using typename T::In;

  template <class U, int N = sizeof(U) + In::k>
  struct MemDep {
    static constexpr int v = N;
  };

  template <class U, int N = sizeof(U) + In::k>
  static constexpr int fn_dep() {
    return N;
  }

  template <class U, int N = sizeof(U) + In::k>
  using AliasDep = char[N];

  template <class U, int N = sizeof(U) + In::k>
  static constexpr int var_dep = N;

  template <class U, class V = typename In::type>
  struct TypeDep {
    static constexpr int v = sizeof(U) + sizeof(V);
  };

  template <class U, class V = In>
  struct DirectDep {
    using type = V;
    static constexpr int v = sizeof(U) + sizeof(V);
  };

  template <class U, class V = const In&>
  struct QualDep {
    using type = V;
    static constexpr bool ok = is_same<V, const In&>::value;
  };

  template <class U, class V = typename In::type, int N = sizeof(U) + sizeof(V) + In::k>
  struct ChainDep {
    static constexpr int v = N;
  };

  struct Sub {
    static constexpr int w = MemDep<char>::v;
  };

  static constexpr int w = MemDep<char>::v;
  static constexpr int w_fn = fn_dep<char>();
  static constexpr int w_alias = sizeof(AliasDep<char>);
  static constexpr int w_var = var_dep<char>;
  static constexpr int w_type = TypeDep<char>::v;
  static constexpr int w_direct = DirectDep<char>::v;
  static constexpr bool w_qual = QualDep<char>::ok;
  static constexpr int w_chain = ChainDep<char>::v;
  using direct_t = typename DirectDep<char>::type;
  using qual_t = typename QualDep<char>::type;
  int y = MemDep<char>::v;
};

template <class A, class T> struct BaseWrap : T {};

template <class A> struct Outer {
  template <class T> struct Box2 : BaseWrap<A, T> {
    using typename BaseWrap<A, T>::In;
    template <class U, int N = sizeof(U) + In::k>
    struct MemDep {
      static constexpr int v = N;
    };
    static constexpr int w = MemDep<char>::v;
  };
};

template <class A> constexpr int local_in_generic_lambda() {
  auto lam = []<class T>() {
    struct Local : T {
      using typename T::In;
      using Check = In;
      static constexpr int v() { return Check::k + In::k; }
    };
    return Local::v();
  };
  return lam.template operator()<Base>();
}

static_assert(Box<Base>::w == 8);
static_assert(Box<Base>::MemDep<char>::v == 8);
static_assert(Box<Base>::MemDep<int>::v == static_cast<int>(sizeof(int)) + 7);
static_assert(Box<Base>::w_fn == 8);
static_assert(Box<Base>::fn_dep<int>() == static_cast<int>(sizeof(int)) + 7);
static_assert(Box<Base>::w_alias == 8);
static_assert(Box<Base>::w_var == 8);
static_assert(Box<Base>::w_type == 1 + static_cast<int>(sizeof(short)));
static_assert(Box<Base>::w_direct == 1 + static_cast<int>(sizeof(Base::In)));
static_assert(Box<Base>::w_qual);
static_assert(is_same<Box<Base>::direct_t, Base::In>::value);
static_assert(is_same<Box<Base>::qual_t, const Base::In&>::value);
static_assert(Box<Base>::w_chain == 1 + static_cast<int>(sizeof(short)) + 7);
static_assert(Box<Base>::Sub::w == 8);

static_assert(Box<Base2>::w == 101);
static_assert(Box<Base2>::MemDep<char>::v == 101);
static_assert(Box<Base2>::w_fn == 101);
static_assert(Box<Base2>::w_type == 1 + static_cast<int>(sizeof(long long)));
static_assert(Box<Base2>::w_direct == 1 + static_cast<int>(sizeof(Base2::In)));
static_assert(Box<Base2>::w_chain == 1 + static_cast<int>(sizeof(long long)) + 100);
static_assert(Box<Base2>::Sub::w == 101);

static_assert(Outer<int>::Box2<Base>::w == 8);
static_assert(Outer<int>::Box2<Base2>::w == 101);
static_assert(local_in_generic_lambda<int>() == 14);

constexpr Box<Base> b1{};
constexpr Box<Base2> b2{};
static_assert(b1.y == 8);
static_assert(b2.y == 101);

int main() {
  Box<Base> r1{};
  Box<Base2> r2{};
  if (r1.y != 8 || Box<Base>::w != 8 || Box<Base>::MemDep<char>::v != 8) return 1;
  if (Box<Base>::w_fn != 8 || Box<Base>::w_alias != 8 || Box<Base>::w_var != 8) return 2;
  if (Box<Base>::w_type != 1 + static_cast<int>(sizeof(short))) return 3;
  if (Box<Base>::w_direct != 1 + static_cast<int>(sizeof(Base::In))) return 4;
  if (Box<Base>::w_chain != 1 + static_cast<int>(sizeof(short)) + 7) return 5;
  if (Box<Base>::Sub::w != 8) return 6;
  if (r2.y != 101 || Box<Base2>::w != 101 || Box<Base2>::MemDep<char>::v != 101) return 7;
  if (Outer<int>::Box2<Base>::w != 8 || Outer<int>::Box2<Base2>::w != 101) return 8;
  if (local_in_generic_lambda<int>() != 14) return 9;
  return 0;
}
