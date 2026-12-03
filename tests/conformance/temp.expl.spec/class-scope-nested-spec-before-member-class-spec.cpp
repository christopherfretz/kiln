// [temp.expl.spec]/2,17 (CWG 727, WP-4061): a class-scope class
// specialization may itself contain a variable template specialization
// that is replayed when the enclosing class is instantiated.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20

template<class T> struct O {
  template<class U> struct I { static constexpr int value = 1; };
  template<class U> struct C {};
  template<> struct C<int> {
    template<class U> static constexpr int v = 2;
    template<> constexpr int v<int> = 3;
  };
};

template<> template<> struct O<char>::I<short> { static constexpr int value = 4; };

static_assert(O<char>::I<short>::value == 4);
static_assert(O<char>::C<int>::v<int> == 3 && O<char>::C<int>::v<short> == 2);

// Both parts of the qualifier can instantiate an explicit specialization.
template<class T> struct Outer {
  template<class U> static constexpr int v = 1;
  template<> constexpr int v<int> = 2;
  template<class U> struct Inner {
    template<class V> static constexpr int v = 3;
    template<> constexpr int v<int> = 4;
    template<class V> struct Member { static constexpr int value = 5; };
  };
};

template<> template<> template<> struct Outer<char>::Inner<short>::Member<long> {
  static constexpr int value = 6;
};

static_assert(Outer<char>::v<int> == 2);
static_assert(Outer<char>::Inner<short>::v<int> == 4);
static_assert(Outer<char>::Inner<short>::Member<long>::value == 6);
static_assert(Outer<char>::Inner<short>::Member<int>::value == 5);
