// [temp.expl.spec]/2-3 (CWG 727), [temp.mem]: a class-scope explicit
// specialization does not add a template parameter level to its members.
//@ expect: run
//@ std: c++26
//@ exit: 0

template<class A> struct O {
  template<class T> struct I {};
  template<> struct I<int> {
    template<class U> static U id(U u) { return u; }
    template<class U> U conv() const { return U(sizeof(A)); }

    template<class U> struct Box { U value; };
    template<class U> static constexpr U value = U(3);
    template<auto N> static constexpr auto count = N;

    template<class T> struct Deep {};
    template<> struct Deep<int> {
      template<class U> static U id(U u) { return u; }
      template<class U> struct Box { U value; };
      template<class U> static constexpr U value = U(5);
      template<auto N> static constexpr auto count = N;
    };
  };
};

using Inner = O<char>::I<int>;
using Deep = O<long>::I<int>::Deep<int>;

static_assert(sizeof(Inner::id<long>(1)) == sizeof(long));
static_assert(__is_same(decltype(Inner::id(2.5)), double));
static_assert(__is_same(decltype(Inner::Box<long>{1}.value), long));
static_assert(__is_same(decltype(Inner::Box{2.5}.value), double));
static_assert(__is_same(decltype(Inner::value<long>), const long));
static_assert(Inner::count<4L> == 4L);
static_assert(__is_same(decltype(Inner::count<4L>), const long));

static_assert(__is_same(decltype(Deep::id<long>(1)), long));
static_assert(__is_same(decltype(Deep::id(2.5)), double));
static_assert(__is_same(decltype(Deep::Box<long>{1}.value), long));
static_assert(__is_same(decltype(Deep::Box{2.5}.value), double));
static_assert(__is_same(decltype(Deep::value<long>), const long));
static_assert(Deep::count<6L> == 6L);
static_assert(__is_same(decltype(Deep::count<6L>), const long));

long use_explicit(long n) { return Inner::id<long>(n) + Inner{}.conv<long>(); }
double use_deduced(double d) { return Deep::id(d); }

int main() {
  return use_explicit(41) != 42 || use_deduced(2.5) != 2.5 ||
         Inner::Box{2.5}.value != 2.5 || Deep::Box<long>{7}.value != 7 ||
         Inner::value<long> != 3 || Deep::count<6L> != 6;
}
