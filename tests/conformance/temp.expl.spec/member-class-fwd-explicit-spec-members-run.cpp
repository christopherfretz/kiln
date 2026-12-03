// [temp.expl.spec]/1, /5, /16: when a class template only forward-declares a
// member class (`struct Regular;`), an explicit specialization of that member
// class (`template<> struct O<int>::Regular { ... };`) defines its members and
// member templates, which must be found by qualified lookup in declarations,
// expressions, parameters, `sizeof`, template arguments, explicit/partial
// specializations of those member templates, and dependent contexts. WP-4103.
//@ std: c++20
//@ expect: run
//@ exit: 0

template<class T> struct O {
  struct Regular;
};

template<> struct O<int>::Regular {
  int base = 10;

  struct Nested {
    int v = 7;
    int doubled() const { return v * 2; }
  };

  static int sf() { return 13; }
  static inline int sd = 17;
  static int sd_ool;

  template<class U> struct New {
    int tag = static_cast<int>(sizeof(U));
  };

  template<class U> using Alias = U*;

  template<class U> static int mf(U u) { return static_cast<int>(u) + 1; }
  template<class U> int nmf(U u) const { return base + static_cast<int>(u); }
  template<class U> static constexpr int mv = static_cast<int>(sizeof(U));
};

int O<int>::Regular::sd_ool = 19;

// Explicit and partial specializations of member templates of the explicitly
// specialized member class (exactly one `template<>` header for explicit spec,
// none for the already-specialized `O<int>::Regular`, [temp.expl.spec]/5).
template<> struct O<int>::Regular::New<short> {
  int tag = 99;
};

template<class U> struct O<int>::Regular::New<U*> {
  int tag = 55;
  int ptr = 1;
};

template<> int O<int>::Regular::mf<short>(short s) { return static_cast<int>(s) + 40; }

template<> int O<int>::Regular::nmf<short>(short s) const { return base + static_cast<int>(s) * 3; }

template<> constexpr int O<int>::Regular::mv<short> = 77;

template<class X> int take_size() { return static_cast<int>(sizeof(X)); }

int accept_nested(O<int>::Regular::Nested n) { return n.doubled(); }
int accept_new(O<int>::Regular::New<short> x) { return x.tag; }

template<class T, class U> int dep() {
  typename O<T>::Regular::template New<U> x{};
  typename O<T>::Regular::Nested n{};
  typename O<T>::Regular r{};
  int a = x.tag;
  int b = n.v;
  int c = O<T>::Regular::sf();
  int d = O<T>::Regular::sd;
  int e = O<T>::Regular::template mf<U>(static_cast<U>(2));
  int f = r.template nmf<U>(static_cast<U>(2));
  int g = O<T>::Regular::template mv<U>;
  return a + b + c + d + e + f + g;
}

int main() {
  // 1. Member class template & explicit/partial specializations in local decls,
  //    params, sizeof, functional casts, template arguments.
  O<int>::Regular::New<short> ns{};
  O<int>::Regular::New<char> nc{};
  O<int>::Regular::New<int*> np{};
  if (ns.tag != 99) return 1;
  if (nc.tag != 1) return 2;
  if (np.tag != 55 || np.ptr != 1) return 3;
  if (accept_new(ns) != 99) return 4;
  if (O<int>::Regular::New<short>{}.tag != 99) return 5;
  if (sizeof(O<int>::Regular::New<short>) != sizeof(int)) return 6;
  if (take_size<O<int>::Regular::New<short>>() != static_cast<int>(sizeof(int))) return 7;

  // 2. Member alias template.
  int val = 33;
  O<int>::Regular::Alias<int> ap = &val;
  if (*ap != 33) return 8;
  if (sizeof(O<int>::Regular::Alias<int>) != sizeof(int*)) return 9;

  // 3. Member function templates (static, non-static, explicit, deduced, spec).
  O<int>::Regular r{};
  if (O<int>::Regular::mf<int>(5) != 6) return 10;
  if (O<int>::Regular::mf(5) != 6) return 11;
  if (O<int>::Regular::mf<short>(static_cast<short>(2)) != 42) return 12;
  if (r.nmf<int>(5) != 15) return 13;
  if (r.nmf(5) != 15) return 14;
  if (r.nmf<short>(static_cast<short>(2)) != 16) return 15;

  // 4. Member variable templates (primary & explicit spec).
  if (O<int>::Regular::mv<char> != 1) return 16;
  if (O<int>::Regular::mv<short> != 77) return 17;

  // 5. Nested non-template member class in decl, param, sizeof, cast, targ.
  O<int>::Regular::Nested n{};
  if (n.v != 7 || n.doubled() != 14) return 18;
  if (accept_nested(n) != 14) return 19;
  if (O<int>::Regular::Nested{}.v != 7) return 20;
  if (sizeof(O<int>::Regular::Nested) != sizeof(int)) return 21;
  if (take_size<O<int>::Regular::Nested>() != static_cast<int>(sizeof(int))) return 22;

  // 6. Static member function and static data members.
  if (O<int>::Regular::sf() != 13) return 23;
  if (O<int>::Regular::sd != 17) return 24;
  if (O<int>::Regular::sd_ool != 19) return 25;

  // 7. Dependent context instantiated with T = int, U = short and U = char.
  if (dep<int, short>() != (99 + 7 + 13 + 17 + 42 + 16 + 77)) return 26;
  if (dep<int, char>() != (1 + 7 + 13 + 17 + 3 + 12 + 1)) return 27;

  return 0;
}
