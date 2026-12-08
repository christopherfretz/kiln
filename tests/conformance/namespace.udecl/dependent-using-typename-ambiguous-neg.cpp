// [namespace.udecl], [class.member.lookup]: ambiguous dependent
// `using typename` members of a class template must be diagnosed at template
// definition time for unqualified uses, nested-name-specifier qualifiers,
// qualified current-instantiation uses inside the class, out-of-line member
// return types/parameters/static members, pack + single combinations, and
// mixed `using typename` + non-type `using` declarations.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 75:3 error "reference to 'In' is ambiguous"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 75:8 error "reference to 'In' is ambiguous"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 76:3 error "reference to 'In' is ambiguous"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 77:23 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 78:12 error "reference to 'In' is ambiguous"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 79:12 error "reference to 'In' is ambiguous"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 80:23 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 81:23 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 91:5 error "reference to 'In' is ambiguous"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 92:25 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 86:5 error "reference to 'In' is ambiguous"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 87:25 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 88:14 error "reference to 'In' is ambiguous"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 98:37 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 98:21 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 101:21 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 105:21 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 108:21 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 111:39 error "reference to 'In' is ambiguous"
//@ diag: 73:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 74:21 note "candidate found by name lookup is 'Box::In'"

struct B1 { struct In {}; };
struct B2 {};

template <class T, class U>
struct Box : T, U {
  using typename T::In;
  using typename U::In;
  In g(In);
  In m;
  typename Box<T, U>::In m2;
  typename In::Sub m3;
  typename In::template Rebind<int> m4;
  typename Box<T, U>::In::Sub m5;
  typename Box<T, U>::In::template Rebind<int> m6;
  int gn(int);
  template <class V> int hn(int);
  static int s;
  void body() {
    In x;
    typename Box<T, U>::In y;
    typename In::Sub z;
  }
  struct Inner {
    In ix;
    typename Box<T, U>::In iy;
  };
  void nested_param(int);
};

template <class T, class U>
typename Box<T, U>::In Box<T, U>::g(In a) { return a; }

template <class T, class U>
typename Box<T, U>::In::Sub Box<T, U>::gn(int) { return {}; }

template <class T, class U>
template <class V>
typename Box<T, U>::In::template Rebind<V> Box<T, U>::hn(int) { return {}; }

template <class T, class U>
typename Box<T, U>::In Box<T, U>::s = {};

template <class T, class U>
void Box<T, U>::nested_param(typename In::Sub a) {}

template <class U, class... Ts>
struct Mix : U, Ts... {
  using typename Ts::In...;
  using typename U::In;
  In g(In);
};

template <class T, class U>
struct TypeVal : T, U {
  using typename T::In;
  using U::In;
  In g(In);
  typename TypeVal<T, U>::In m;
  int f() { return In; }
};

int main() {}
