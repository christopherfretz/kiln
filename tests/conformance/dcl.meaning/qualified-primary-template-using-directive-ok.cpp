// WP-4598. Template specializations and template-id qualifiers use ordinary lookup.
//@ std: c++20
//@ oracle: gcc

namespace Owner {
  template<class T> struct Select;
  template<class T> struct Outer { template<class U> struct Inner; };
}
namespace Via { using namespace Owner; }

template<class T> struct Via::Select<T*> { static constexpr int value = 1; };
template<> struct Via::Select<int> { static constexpr int value = 2; };
template<class T> template<class U> struct Via::Outer<T>::Inner {
  static constexpr int value = 3;
};
static_assert(Owner::Select<int*>::value == 1);
static_assert(Owner::Select<int>::value == 2);
static_assert(Owner::Outer<int>::Inner<int>::value == 3);

namespace Direct {
  inline namespace Current { template<class T> struct Owned; }
  using namespace Owner;
}
template<class T> struct Direct::Owned { static constexpr int value = 4; };
static_assert(Direct::Current::Owned<int>::value == 4);
