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
//@ diag: 258:3 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 258:8 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 259:3 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 260:23 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 261:12 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 262:12 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 263:23 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 264:23 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 268:18 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 269:23 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 270:29 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 271:18 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 271:22 error "expected class name"
//@ diag: 272:29 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 272:33 error "expected class name"
//@ diag: 273:18 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 274:29 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 302:5 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 303:25 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 277:11 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 278:19 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 279:26 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 281:5 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 282:25 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 283:14 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 284:17 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 285:13 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 286:14 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 287:22 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 288:24 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 289:26 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 290:16 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 290:11 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 291:12 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 291:7 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 292:12 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 293:21 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 293:16 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 294:27 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 294:22 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 295:17 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 296:23 error "reference to 'In' is ambiguous"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 297:17 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 298:13 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 299:22 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 310:27 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 313:38 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 316:37 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 316:21 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 319:21 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 323:21 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 326:21 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 329:39 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 333:15 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 334:11 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 335:14 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 335:9 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 336:10 error "reference to 'In' is ambiguous"
//@ diag: 256:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 257:21 note "candidate found by name lookup is 'Box::In'"
//@ diag: 343:3 error "reference to 'In' is ambiguous"
//@ diag: 342:21 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 341:22 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 343:8 error "reference to 'In' is ambiguous"
//@ diag: 342:21 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 341:22 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 344:17 error "reference to 'In' is ambiguous"
//@ diag: 342:21 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 341:22 note "candidate found by name lookup is 'Mix::In'"
//@ diag: 351:3 error "reference to 'In' is ambiguous"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 351:8 error "reference to 'In' is ambiguous"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 352:27 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 356:40 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 357:46 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 358:40 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 359:46 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 360:15 error "reference to 'In' is ambiguous"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 361:27 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 362:34 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 364:17 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 365:13 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 366:14 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 367:26 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 368:28 error "reference to 'In' is ambiguous"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 371:12 error "reference to 'In' is ambiguous"
//@ diag: 350:12 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 349:21 note "candidate found by name lookup is 'TypeVal::In'"
//@ diag: 381:15 error "reference to 'In' is ambiguous"
//@ diag: 378:21 note "candidate found by name lookup is 'ValType::In'"
//@ diag: 377:12 note "candidate found by name lookup is 'ValType::In'"
//@ diag: 383:17 error "reference to 'In' is ambiguous"
//@ diag: 377:12 note "candidate found by name lookup is 'ValType::In'"
//@ diag: 378:21 note "candidate found by name lookup is 'ValType::In'"
//@ diag: 384:13 error "reference to 'In' is ambiguous"
//@ diag: 377:12 note "candidate found by name lookup is 'ValType::In'"
//@ diag: 378:21 note "candidate found by name lookup is 'ValType::In'"

struct B1 { struct In {}; };
struct B2 {};
template <class T> struct WrapBase { struct type {}; };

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
  struct BaseTarg1 : WrapBase<TypeVal::In>::type {};
  struct BaseTarg2 : WrapBase<TypeVal<T, U>::In>::type {};
  struct BaseTarg3 : WrapBase<TypeVal::In> {};
  struct BaseTarg4 : WrapBase<TypeVal<T, U>::In> {};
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
