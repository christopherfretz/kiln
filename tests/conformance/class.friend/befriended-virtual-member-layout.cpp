// [class.friend]/1, [class.virtual]/1, [class.abstract]/2, [class.prop]:
// a friend declaration naming a virtual member function of another class
// declares no member of the befriending class, which stays non-polymorphic,
// non-abstract, trivially copyable and empty or as large as its own members
// (WP-5993): plain, final, nested, local and in a class template instance.
//@ expect: compile-ok
//@ strict-diags
//@ std: c++20
struct M {
  virtual int m();
  virtual int pure() = 0;
  virtual ~M();
  M& operator=(const M&);
};

struct P { friend int M::m(); int i; };
static_assert(sizeof(P) == sizeof(int) && !__is_polymorphic(P) && !__is_abstract(P));
static_assert(__is_trivially_copyable(P) && __is_standard_layout(P) && __is_aggregate(P));
static_assert(!__has_virtual_destructor(P));
constexpr P p{3};
static_assert(p.i == 3);

struct Pure { friend int M::pure(); int i; };
static_assert(sizeof(Pure) == sizeof(int) && !__is_abstract(Pure));
constexpr Pure pure{4};

struct Empty { friend int M::m(); friend int M::pure(); friend M::~M(); };
static_assert(__is_empty(Empty) && sizeof(Empty) == 1);
struct FromEmpty : Empty { int i; };
static_assert(sizeof(FromEmpty) == sizeof(int));

struct Final final { friend int M::m(); int i; };
static_assert(sizeof(Final) == sizeof(int) && !__is_polymorphic(Final));

struct Dtor { friend M::~M(); int i; };
static_assert(__is_trivially_destructible(Dtor) && !__has_virtual_destructor(Dtor));

struct Assign { friend M& M::operator=(const M&); int i; };
static_assert(__is_assignable(Assign&, const Assign&));
static_assert(__is_trivially_assignable(Assign&, const Assign&));
static_assert(__is_trivially_copyable(Assign));
struct AssignRef { friend M& M::operator=(const M&); int& r; };
static_assert(!__is_assignable(AssignRef&, const AssignRef&));

struct Outer { struct In { friend int M::m(); int i; }; In in; };
static_assert(sizeof(Outer) == sizeof(int) && !__is_polymorphic(Outer::In));

template <class T> struct A {
  friend int M::m();
  friend M::~M();
  friend M& M::operator=(const M&);
  T t;
  struct In { friend int M::pure(); T t; };
};
static_assert(sizeof(A<char>) == 1 && !__is_polymorphic(A<char>));
static_assert(__is_trivially_copyable(A<int>) && __is_assignable(A<int>&, const A<int>&));
static_assert(sizeof(A<int>::In) == sizeof(int) && !__is_abstract(A<int>::In));

// A virtual function of its own still counts, whatever it befriends.
struct Own { friend int M::m(); virtual int own(); int i; };
static_assert(__is_polymorphic(Own) && !__is_abstract(Own) && sizeof(Own) == 2 * sizeof(void*));
struct OwnPure { friend int M::m(); virtual int own() = 0; };
static_assert(__is_abstract(OwnPure));
// So does one that a class befriends in itself.
struct Self { virtual int m(); friend int Self::m(); int i; };
static_assert(__is_polymorphic(Self) && sizeof(Self) == 2 * sizeof(void*));

void f() {
  struct L { friend int M::m(); int i; };
  static_assert(sizeof(L) == sizeof(int) && !__is_polymorphic(L));
}
