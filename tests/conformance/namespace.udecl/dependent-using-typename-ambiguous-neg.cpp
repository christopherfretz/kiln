// [namespace.udecl], [class.member.lookup]: ambiguous dependent
// `using typename` members of a class template must be diagnosed at template
// definition time for unqualified uses, nested-name-specifier qualifiers,
// qualified current-instantiation uses inside the class, base-specifiers,
// mem-initializers, current-instantiation member accesses and destructors,
// out-of-line member return types/parameters/static members/nested classes,
// pack + single combinations, and mixed `using typename` + non-type `using`
// declarations.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ args: -ferror-limit=0
//@ diag: 245:3 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 245:8 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 246:3 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 247:23 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 248:12 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 249:12 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 250:23 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 251:23 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 255:18 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:23 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:29 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 258:18 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 258:22 error "expected class name"
//@ diag: 259:29 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 259:33 error "expected class name"
//@ diag: 260:18 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 261:29 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 289:5 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 290:25 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 264:11 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 265:19 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 266:26 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 268:5 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 269:25 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 270:14 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 271:17 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 272:13 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 273:14 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 274:22 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 275:24 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 276:26 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 277:16 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 277:11 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 278:12 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 278:7 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 279:12 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 280:21 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 280:16 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 281:27 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 281:22 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 282:17 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 283:23 error "reference to 'In' is ambiguous"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 284:17 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 285:13 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 286:22 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 297:27 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 300:38 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 303:37 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 303:21 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 306:21 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 310:21 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 313:21 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 316:39 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 320:15 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 321:11 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 322:14 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 322:9 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 323:10 error "reference to 'In' is ambiguous"
//@ diag: 243:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 244:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 330:3 error "reference to 'In' is ambiguous"
//@ diag: 329:21 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 328:22 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 330:8 error "reference to 'In' is ambiguous"
//@ diag: 329:21 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 328:22 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 331:17 error "reference to 'In' is ambiguous"
//@ diag: 329:21 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 328:22 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 338:3 error "reference to 'In' is ambiguous"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 338:8 error "reference to 'In' is ambiguous"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 339:27 error "reference to 'In' is ambiguous"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 343:15 error "reference to 'In' is ambiguous"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 344:27 error "reference to 'In' is ambiguous"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 345:34 error "reference to 'In' is ambiguous"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 347:17 error "reference to 'In' is ambiguous"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 348:13 error "reference to 'In' is ambiguous"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 349:14 error "reference to 'In' is ambiguous"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:26 error "reference to 'In' is ambiguous"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 351:28 error "reference to 'In' is ambiguous"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 354:12 error "reference to 'In' is ambiguous"
//@ diag: 337:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 336:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 364:15 error "reference to 'In' is ambiguous"
//@ diag: 361:21 note "candidate found by name lookup is 'ValType::In'"
//@ diag: 360:12 note "candidate found by name lookup is 'ValType::In'"
//@ diag: 366:17 error "reference to 'In' is ambiguous"
//@ diag: 360:12 note "candidate found by name lookup is 'ValType::In'"
//@ diag: 361:21 note "candidate found by name lookup is 'ValType::In'"
//@ diag: 367:13 error "reference to 'In' is ambiguous"
//@ diag: 360:12 note "candidate found by name lookup is 'ValType::In'"
//@ diag: 361:21 note "candidate found by name lookup is 'ValType::In'"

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
  struct Base1 : In {};
  struct Base2 : Box::In {};
  struct Base3 : Box<T, U>::In {};
  struct Base4 : In::Sub {};
  struct Base5 : Box<T, U>::In::Sub {};
  struct Base6 : In::template Rebind<int> {};
  struct Base7 : Box<T, U>::In::template Rebind<int> {};
  struct Base8;
  struct Base9;
  Box() : In() {}
  Box(int) : Box::In() {}
  Box(long) : Box<T, U>::In() {}
  void body(Box& o, Box<T, U>& o2) {
    In x;
    typename Box<T, U>::In y;
    typename In::Sub z;
    (void)this->In;
    (void)o.In;
    (void)o2.In;
    (void)this->Box::In;
    (void)o.Box<T, U>::In;
    (void)this->template In<int>();
    this->In::~In();
    o.In::~In();
    this->~In();
    this->Box::In::~In();
    this->Box<T, U>::In::~In();
    this->Box::~In();
    this->Box<T, U>::~In();
    (void)this->In::x;
    (void)o.In::x;
    (void)this->Box::In::x;
  }
  struct Inner {
    In ix;
    typename Box<T, U>::In iy;
  };
  void nested_param(int);
  void ool_member(Box& o);
};

template <class T, class U>
struct Box<T, U>::Base8 : In {};

template <class T, class U>
struct Box<T, U>::Base9 : Box<T, U>::In {};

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

template <class T, class U>
void Box<T, U>::ool_member(Box& o) {
  (void)this->In;
  (void)o.In;
  this->In::~In();
  this->~In();
}

template <class U, class... Ts>
struct Mix : U, Ts... {
  using typename Ts::In...;
  using typename U::In;
  In g(In);
  struct Base : In {};
};

template <class T, class U>
struct TypeVal : T, U {
  using typename T::In;
  using U::In;
  In g(In);
  typename TypeVal<T, U>::In m;
  struct Base1 : In {};
  struct Base2 : TypeVal::In {};
  struct Base3 : TypeVal<T, U>::In {};
  TypeVal() : In() {}
  TypeVal(int) : TypeVal::In() {}
  TypeVal(long) : TypeVal<T, U>::In() {}
  int f(TypeVal& o, TypeVal<T, U>& o2) {
    (void)this->In;
    (void)o.In;
    (void)o2.In;
    (void)this->TypeVal::In;
    (void)o.TypeVal<T, U>::In;
    this->In::~In();
    this->~In();
    return In;
  }
};

template <class T, class U>
struct ValType : T, U {
  using U::In;
  using typename T::In;
  struct Base1 : In {};
  struct Base3 : ValType<T, U>::In {};
  ValType() : In() {}
  void f(ValType& o) {
    (void)this->In;
    (void)o.In;
    this->In::~In();
    this->~In();
  }
};

int main() {}
