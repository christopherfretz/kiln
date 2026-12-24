// [basic.stc.static]/2, [class.base.init]/9 (WP-5909): a variable nothing uses
// is dropped when its initialization cannot do anything: a constant or a
// plain read as default member initializer, the address or an element of an
// array literal, a cast to a pointer that may fail, or a call only in an
// operand that is not selected or not evaluated ([expr.typeid]/4). The last
// three are emitted: a volatile read and a failed cast to a reference do
// something.
//@ expect: ir
//@ std: c++20
//@ requires: clang>=22
//@ args: -Wno-unused-variable
namespace std { class type_info; }
int call();
extern int plain;
extern volatile int vol;
struct Constant { int f = 3; };
static Constant constant{};
struct Read { int f = plain; };
static Read read{};
static auto capture = [i = plain] { return i; };
static int generic = _Generic(1, int: plain, default: call());
static int chosen = __builtin_choose_expr(1, plain, call());
struct Base { virtual ~Base(); };
struct Derived : Base {};
extern Base *pointer;
struct Cast { Derived *f = dynamic_cast<Derived *>(pointer); };
static Cast cast{};
struct Type { const std::type_info &f = typeid(call()); int g = plain; };
static Type type{};
struct Destroyed { int k; ~Destroyed(); };
static Destroyed *literal = (Destroyed[2]){{1}, {2}};
static int element = ((Destroyed[2]){{1}, {2}})[0].k;

struct Volatile { int f = vol; };
static Volatile kept_volatile{};
extern Base &base;
static Derived &kept_cast = dynamic_cast<Derived &>(base);
struct Call { int f = call(); };
static Call kept_call{};
