// The comments check the named entity: + USED, - no USED,
// r REFERENCED only, n neither bit, d used by a discarded statement's default (level 19),
// o Clang marks an unused out-of-class defaulted member used,
// c Clang marks a defaulted comparison used even in a template pattern.

void free_call();                       // + free_call
void redeclared_call();                // + redeclared_call
void redeclared_call();
void address_fn();                      // + address_fn
void decay_fn();                        // + decay_fn
int overload_fn(int);                   // + overload_fn
int overload_fn(long);
namespace adl { struct Arg {}; void found(Arg); } // + adl::found

extern int external_value;              // + external_value
extern int external_store;              // + external_store
extern int external_address;            // + external_address
extern int external_redeclared;         // + external_redeclared
int external_redeclared;
thread_local int thread_local_value;    // + thread_local_value
constexpr int constexpr_read = 1;       // - constexpr_read
constexpr int constexpr_address = 2;    // + constexpr_address
const int const_read = 3;                // - const_read
extern int const_ref_source;            // + const_ref_source
constexpr int& const_ref = const_ref_source; // - const_ref
void use_ordinary(int input) {          // + use_ordinary::input
    free_call(); redeclared_call();
    auto a = &address_fn;
    auto b = decay_fn;
    (void)overload_fn(1);
    found(adl::Arg{});
    external_store = external_value;
    auto c = &external_address;
    ++external_redeclared;
    ++thread_local_value;
    int read_local = input;             // + use_ordinary::read_local
    int untouched_local = 0;            // - use_ordinary::untouched_local
    int capture_me = 1;                 // + use_ordinary::capture_me
    auto capture = [capture_me] { return capture_me; };
    auto read = constexpr_read + const_read + const_ref;
    auto d = &constexpr_address;
    static int local_static;            // + use_ordinary::local_static
    ++local_static;
    ++read_local;
}

struct Ordinary {
    int data;                           // - Ordinary::data
    static int static_data;             // + Ordinary::static_data
    void called() const;                // + Ordinary::called
    void addressed();                   // + Ordinary::addressed
    static void static_called();        // + Ordinary::static_called
    virtual void virtual_called();      // + Ordinary::virtual_called
    virtual void pure_called() = 0;     // - Ordinary::pure_called
    virtual void pure_qualified() = 0;  // + Ordinary::pure_qualified
    operator int() const;               // + Ordinary::operator int
};
void use_members(Ordinary& x) {
    x.called();
    auto pmf = &Ordinary::addressed;
    auto pmd = &Ordinary::data;
    Ordinary::static_called();
    ++Ordinary::static_data;
    x.virtual_called();
    x.pure_called();
    x.Ordinary::pure_qualified();
    int value = x;
}

struct StaticViaObject {
    static constexpr int object_read = 1; // r StaticViaObject::object_read
    static constexpr int object_address = 2; // + StaticViaObject::object_address
    static int shared_static;            // + StaticViaObject::shared_static
    static int pattern_static;           // r StaticViaObject::pattern_static
};
int read_static(StaticViaObject& x) { return x.object_read; }
const int* address_static(StaticViaObject& x) { return &x.object_address; }
template<class T> void read_shared_static(StaticViaObject& x) { ++x.shared_static; }
template<class T> void pattern_static_only(StaticViaObject& x) { ++x.pattern_static; }
template void read_shared_static<int>(StaticViaObject&);

int sizeof_call();                      // - sizeof_call
int noexcept_call();                    // - noexcept_call
int decltype_call();                    // - decltype_call
int requirement_call();                 // - requirement_call
extern int sizeof_value;                // - sizeof_value
extern int decltype_value;              // - decltype_value
void discard_fn();                      // - discard_fn
extern int discard_value;               // - discard_value
void always_potential();                // + always_potential
void selected_branch();                 // + selected_branch
void unselected_branch();               // - unselected_branch
static_assert(sizeof(sizeof_call()) + sizeof(sizeof_value));
static_assert(noexcept(noexcept_call()) || !noexcept(noexcept_call()));
using DN = decltype(decltype_call());
using DV = decltype((decltype_value));
static_assert(requires { requirement_call(); });
void use_branches() {
    if constexpr (false) { discard_fn(); ++discard_value; }
    if (false) always_potential();
    if constexpr (true) selected_branch(); else unselected_branch();
}

extern int used_only_by_instantiation;  // + used_only_by_instantiation
extern int shared_value;                // + shared_value
extern int uninstantiated_value;        // r uninstantiated_value
void used_at_end_of_tu();                // + used_at_end_of_tu
void shared_function();                 // + shared_function
void uninstantiated_function();         // r uninstantiated_function
struct Instantiated {
    void dependent_member();            // + Instantiated::dependent_member
    static int dependent_static;        // + Instantiated::dependent_static
};
struct Uninstantiated {
    void dependent_unused();            // n Uninstantiated::dependent_unused
    static int dependent_unused_data;   // n Uninstantiated::dependent_unused_data
};
template<class T> void run_template(T& item) { // + run_template
    used_at_end_of_tu();
    item.dependent_member();
    ++T::dependent_static;
    ++used_only_by_instantiation;
    shared_function();
    (void)shared_value;
}
template<class T> void never_instantiated(T& item) { // - never_instantiated
    uninstantiated_function();
    ++uninstantiated_value;
    item.dependent_unused();
    ++T::dependent_unused_data;
}
void request_instantiation(Instantiated& item) { run_template(item); }

template<class T> struct MemberPattern {
    void pattern_only_member();         // n MemberPattern::pattern_only_member
    static int pattern_only_data;        // n MemberPattern::pattern_only_data
};
template<class T> void reference_dependent_members(MemberPattern<T>& x) {
    x.pattern_only_member();
    (void)x.pattern_only_data;
}

void inline_member_body();              // + inline_member_body
void out_of_line_member_body();         // r out_of_line_member_body
template<class T> struct ExternTemplate {
    void inside() { inline_member_body(); } // + ExternTemplate::inside
    void outside();                      // + ExternTemplate::outside
};
template<class T> void ExternTemplate<T>::outside() { out_of_line_member_body(); }
extern template struct ExternTemplate<int>;
void use_extern_template(ExternTemplate<int>& x) { x.inside(); x.outside(); }

void default_callee();                  // + default_callee
int unused_default_source();            // r unused_default_source
extern int unused_default_variable;     // r unused_default_variable
int default_source();                   // + default_source
extern int default_variable;            // + default_variable
void has_default(int = default_source() + default_variable);
void has_unused_default(int = unused_default_source() + unused_default_variable);
void call_default() { has_default(); has_unused_default(0); default_callee(); }
int decltype_default_source();          // + decltype_default_source
int with_decltype_default(int = decltype_default_source());
using DefaultResult = decltype(with_decltype_default());
extern int sizeof_default_source;       // + sizeof_default_source
int with_sizeof_default(int = sizeof_default_source);
static_assert(sizeof(with_sizeof_default()));
inline int discarded_default_callee() { return 17; } // d discarded_default_callee
int has_discarded_default(int = discarded_default_callee());
void discarded_default_call() {
    if constexpr (false) (void)has_discarded_default();
}

struct LocalDtor { ~LocalDtor(); };      // + ~LocalDtor
struct ArrayDtor { ~ArrayDtor(); };      // + ~ArrayDtor
struct ArrayInitDtor { ~ArrayInitDtor(); }; // + ~ArrayInitDtor
struct NewArrayDtor { ~NewArrayDtor(); }; // + ~NewArrayDtor
struct DeleteArrayDtor { ~DeleteArrayDtor(); }; // + ~DeleteArrayDtor
struct NewSingleDtor { ~NewSingleDtor(); }; // - ~NewSingleDtor
struct DeleteSingleDtor { ~DeleteSingleDtor(); }; // + ~DeleteSingleDtor
struct ExplicitDtor { ~ExplicitDtor(); }; // + ~ExplicitDtor
struct UnusedDtor { ~UnusedDtor(); };    // - ~UnusedDtor
struct TemporaryDtor { ~TemporaryDtor(); }; // + ~TemporaryDtor
struct PrvalueDtor { ~PrvalueDtor(); };  // + ~PrvalueDtor
PrvalueDtor get_temporary();
void destruction(int n, DeleteArrayDtor* da, DeleteSingleDtor* ds, ExplicitDtor& ex) {
    LocalDtor local;
    ArrayDtor arr[2][2];
    ArrayInitDtor init_arr[2]{};
    (void)new NewArrayDtor[n][2];
    (void)new NewSingleDtor;
    delete[] da;
    delete ds;
    ex.~ExplicitDtor();
    (void)TemporaryDtor{};
    (void)get_temporary();
}

struct MemberDtor { ~MemberDtor(); };    // + ~MemberDtor
struct HolderDtor {
    MemberDtor member;                  // - HolderDtor::member
    ~HolderDtor();                      // + ~HolderDtor
};
HolderDtor global_holder;
struct BaseDtor { ~BaseDtor(); };        // + ~BaseDtor
struct DerivedDtor : BaseDtor {};
DerivedDtor global_derived;
struct ArrayMemberDtor { ~ArrayMemberDtor(); }; // + ~ArrayMemberDtor
struct ArrayHolderDtor { ArrayMemberDtor elems[2][3]; ~ArrayHolderDtor(); };
ArrayHolderDtor global_array_holder;
struct VirtualBaseDtor { ~VirtualBaseDtor(); }; // + ~VirtualBaseDtor
struct VirtualHolderDtor : virtual VirtualBaseDtor {};
VirtualHolderDtor global_virtual_holder;
struct DeclOnlyDtor { ~DeclOnlyDtor(); }; // - ~DeclOnlyDtor
struct DeclOnlyHolder { DeclOnlyDtor member; ~DeclOnlyHolder(); };
extern DeclOnlyHolder declared_holder;
struct ArgDtor { ~ArgDtor(); };          // + ~ArgDtor
void take_arg(ArgDtor);
void pass_arg(ArgDtor& x) { take_arg(x); }
struct BracedArgDtor { ~BracedArgDtor(); }; // + ~BracedArgDtor
void take_braced_arg(BracedArgDtor);
void pass_braced_arg() { take_braced_arg({}); }
struct CalleeArgDtor { ~CalleeArgDtor(); }; // - ~CalleeArgDtor
void define_arg(CalleeArgDtor) {}
struct UnevalArgDtor { ~UnevalArgDtor(); }; // - ~UnevalArgDtor
int take_uneval_arg(UnevalArgDtor);
static_assert(sizeof(take_uneval_arg({})));

struct UnevaluatedAllocation {
    static void* operator new(unsigned long); // r UnevaluatedAllocation::operator new
    static void operator delete(void*); // r UnevaluatedAllocation::operator delete
};
using NewUnevaluated = decltype(new UnevaluatedAllocation);
void del_unevaluated(UnevaluatedAllocation* p) { (void)sizeof((delete p, 0)); }
struct PatternAllocation {
    static void* operator new(unsigned long); // r PatternAllocation::operator new
    static void operator delete(void*); // r PatternAllocation::operator delete
};
template<class T> void unused_allocation() { (void)new PatternAllocation; }
struct SharedNewArray { ~SharedNewArray(); }; // + ~SharedNewArray
template<class T> void shared_allocation() { (void)new SharedNewArray[2]; }
template void shared_allocation<int>();

struct InheritedBase {
    InheritedBase(int);                 // + InheritedBase::InheritedBase
    ~InheritedBase();                   // + ~InheritedBase
};
struct Inherited : InheritedBase { using InheritedBase::InheritedBase; };
Inherited global_inherited(0);
struct CopyBase {
    CopyBase(const CopyBase&);          // + CopyBase::CopyBase
    CopyBase& operator=(const CopyBase&); // + CopyBase::operator=
    ~CopyBase();                        // + ~CopyBase
};
struct Defaulted : CopyBase {
    Defaulted(const Defaulted&) = default; // + Defaulted::Defaulted
    Defaulted& operator=(const Defaulted&) = default; // + Defaulted::operator=
    ~Defaulted() = default;             // + ~Defaulted
};
void copy_and_assign(Defaulted& obj) {
    Defaulted copy(obj);
    obj = copy;
}

struct OutOfClassDefault { OutOfClassDefault(); };
OutOfClassDefault::OutOfClassDefault() = default; // o OutOfClassDefault::OutOfClassDefault
template<class T> struct ExplicitDefault { ExplicitDefault(); };
template<class T> ExplicitDefault<T>::ExplicitDefault() = default;
template struct ExplicitDefault<int>;  // o ExplicitDefault

namespace std {
struct strong_ordering {
    int value;
    constexpr operator int() const { return value; }
    static const strong_ordering less, equal, greater;
};
constexpr strong_ordering strong_ordering::less{-1};
constexpr strong_ordering strong_ordering::equal{0};
constexpr strong_ordering strong_ordering::greater{1};
}
struct PatternEquality {
    int value;
    bool operator==(const PatternEquality&) const = default; // c PatternEquality::operator==
};
struct PatternSpaceship {
    int value;
    auto operator<=>(const PatternSpaceship&) const = default; // c PatternSpaceship::operator<=>
};
template<class T> void unused_comparisons(PatternEquality eq, PatternSpaceship cmp) {
    (void)(eq == eq);
    (void)(cmp <=> cmp);
}

int static_pattern_initializer();       // r static_pattern_initializer
template<class T> struct StaticPattern { static int value; };
template<class T> int StaticPattern<T>::value = static_pattern_initializer();
template<class T> int unused_static_pattern() { return StaticPattern<int>::value; }

struct VirtualDelete {
    virtual ~VirtualDelete();           // + ~VirtualDelete
    static void operator delete(void*); // + VirtualDelete::operator delete
};
VirtualDelete::~VirtualDelete() {}

// Trivial default-initialization still selects subobject constructors.
struct MemberCtor { MemberCtor(int); constexpr MemberCtor() = default; }; // + MemberCtor::MemberCtor
struct MemberCtorHolder { MemberCtor member; };
MemberCtorHolder member_ctor_holder;
struct BaseCtor { BaseCtor(int); constexpr BaseCtor() = default; }; // + BaseCtor::BaseCtor
struct BaseCtorHolder : BaseCtor {};
BaseCtorHolder base_ctor_holder;
struct ArrayCtor { ArrayCtor(int); constexpr ArrayCtor() = default; }; // + ArrayCtor::ArrayCtor
struct ArrayCtorHolder { ArrayCtor members[2][3]; };
struct NestedCtorHolder { ArrayCtorHolder holder; };
NestedCtorHolder nested_ctor_holders[2];
struct NewMemberCtor { NewMemberCtor(int); constexpr NewMemberCtor() = default; }; // + NewMemberCtor::NewMemberCtor
struct NewCtorHolder { NewMemberCtor member; };
auto new_ctor_holder = new NewCtorHolder;

struct UnusedSubobjectCtor { UnusedSubobjectCtor(int); constexpr UnusedSubobjectCtor() = default; }; // n UnusedSubobjectCtor::UnusedSubobjectCtor
struct UnusedCtorHolder { UnusedSubobjectCtor member; };
extern UnusedCtorHolder unused_ctor_holder;
struct UnevaluatedSubobjectCtor {
    UnevaluatedSubobjectCtor(int);
    constexpr UnevaluatedSubobjectCtor() = default; // n UnevaluatedSubobjectCtor::UnevaluatedSubobjectCtor
};
struct UnevaluatedCtorHolder { UnevaluatedSubobjectCtor member; };
using UnevaluatedConstructor = decltype(UnevaluatedCtorHolder());

// Constant evaluation can need a defaulted member while parsing a pattern
// or discarded branch. An ordinary user-provided member is referenced only.
struct PatternTrivCtor { constexpr PatternTrivCtor() = default; }; // + PatternTrivCtor::PatternTrivCtor
struct PatternUserCtor { constexpr PatternUserCtor() {} }; // + PatternUserCtor::PatternUserCtor
struct PatternDefaultCtor {
    PatternUserCtor member;
    constexpr PatternDefaultCtor() = default; // + PatternDefaultCtor::PatternDefaultCtor
};
struct PatternCtorOnly { constexpr PatternCtorOnly() {} }; // r PatternCtorOnly::PatternCtorOnly
struct PatternUserDtor { constexpr ~PatternUserDtor() {} }; // + PatternUserDtor::~PatternUserDtor
struct PatternDefaultDtor {
    PatternUserDtor member;
    constexpr ~PatternDefaultDtor() = default; // + PatternDefaultDtor::~PatternDefaultDtor
};
template<class T> void unused_special_members() {
    PatternTrivCtor trivial;
    PatternDefaultCtor nontrivial;
    PatternDefaultDtor destructor;
    PatternCtorOnly ordinary;
}
struct DiscardTrivCtor { constexpr DiscardTrivCtor() = default; }; // + DiscardTrivCtor::DiscardTrivCtor
struct DiscardUserCtor { constexpr DiscardUserCtor() {} }; // + DiscardUserCtor::DiscardUserCtor
struct DiscardDefaultCtor {
    DiscardUserCtor member;
    constexpr DiscardDefaultCtor() = default; // + DiscardDefaultCtor::DiscardDefaultCtor
};
struct DiscardCtorOnly { constexpr DiscardCtorOnly() {} }; // r DiscardCtorOnly::DiscardCtorOnly
void discard_special_members() {
    if constexpr (false) {
        DiscardTrivCtor trivial;
        DiscardDefaultCtor nontrivial;
        DiscardCtorOnly ordinary;
    }
}

// Zero-initialization references the trivial default constructor.
struct ValueInitCtor { int member; };     // r ValueInitCtor::ValueInitCtor
int value_init_read() { return ValueInitCtor().member; }
struct ValueInitCastCtor { int member; }; // r ValueInitCastCtor::ValueInitCastCtor
template<class T> int shared_value_init() { return ValueInitCastCtor().member; }
template int shared_value_init<int>();
struct DefaultInitCtor { int member; };   // + DefaultInitCtor::DefaultInitCtor
void default_init() { DefaultInitCtor value; }
struct ValueInitNewCtor { int member; };  // r ValueInitNewCtor::ValueInitNewCtor
auto value_init_new = new ValueInitNewCtor();
struct ValueInitBraceCtor { ValueInitBraceCtor(int); ValueInitBraceCtor() = default; }; // r ValueInitBraceCtor::ValueInitBraceCtor
ValueInitBraceCtor value_init_braced{};
struct ValueInitNonTrivCtor { ValueInitNonTrivCtor() {} }; // + ValueInitNonTrivCtor::ValueInitNonTrivCtor
auto value_init_nontrivial = ValueInitNonTrivCtor();

struct TupleSizeProbe { int first; };
template<unsigned long I> int get(TupleSizeProbe);
namespace std {
template<class T> struct tuple_size;
template<unsigned long I, class T> struct tuple_element;
template<> struct tuple_size<TupleSizeProbe> {
    static constexpr int value = 1;     // r std::tuple_size::value
};
template<> struct tuple_element<0, TupleSizeProbe> { using type = int; };
}
void unpack_size(TupleSizeProbe arg) { auto [unpacked] = arg; }

int unused_member_initializer();       // r unused_member_initializer
struct UnusedMemberInitializer { int member = unused_member_initializer(); };
int used_member_initializer();          // + used_member_initializer
struct UsedMemberInitializer { int member = used_member_initializer(); };
UsedMemberInitializer direct_member_initializer;
int aggregate_member_initializer();     // + aggregate_member_initializer
struct AggregateMemberInitializer { int member = aggregate_member_initializer(); };
AggregateMemberInitializer implicit_member_initializer{};

namespace range_probe {
struct Iter {
    int operator*() const;              // + range_probe::Iter::operator*
    Iter& operator++();                 // + range_probe::Iter::operator++
    bool operator!=(const Iter&) const; // + range_probe::Iter::operator!=
    ~Iter();                            // + ~Iter
};
struct Range {};
Iter begin(Range&);                     // + range_probe::begin
Iter end(Range&);                       // + range_probe::end
void range_body(int);
void loop(Range& r) {
    for (int x : r) range_body(x);
}
}

namespace std {
template<class R, class... Args> struct coroutine_traits {
    using promise_type = typename R::promise_type;
};
template<class P = void> struct coroutine_handle {
    static coroutine_handle from_address(void*) noexcept;
    operator coroutine_handle<>() const noexcept;
};
}
namespace coro_probe {
struct Awaiter {
    bool await_ready() const noexcept;  // + coro_probe::Awaiter::await_ready
    void await_suspend(std::coroutine_handle<>) const noexcept; // + coro_probe::Awaiter::await_suspend
    void await_resume() const noexcept; // + coro_probe::Awaiter::await_resume
    ~Awaiter();                         // + ~Awaiter
};
struct Task {
    struct promise_type {
        Task get_return_object();       // + coro_probe::Task::promise_type::get_return_object
        Awaiter initial_suspend() noexcept; // + coro_probe::Task::promise_type::initial_suspend
        Awaiter final_suspend() noexcept; // + coro_probe::Task::promise_type::final_suspend
        void return_void();             // + coro_probe::Task::promise_type::return_void
        void unhandled_exception();     // + coro_probe::Task::promise_type::unhandled_exception
        Awaiter yield_value(int);       // + coro_probe::Task::promise_type::yield_value
        ~promise_type() noexcept;       // + ~promise_type
    };
};
Task coroutine_main() { co_yield 1; co_return; }
}

// A non-dependent default template argument and noexcept-specifier are
// odr-used by the specialization that needs them, also when it is needed
// from an unevaluated operand.
constexpr int default_targ_call() { return 1; }     // + default_targ_call
int default_targ_address();                          // + default_targ_address
constexpr int default_targ_class() { return 3; }    // + default_targ_class
constexpr int default_targ_sizeof() { return 4; }   // + default_targ_sizeof
template<int N = default_targ_call()> int default_targ_fn() { return N; }
template<int (*P)() = &default_targ_address> int default_targ_ptr() { return 0; }
template<int N = default_targ_class()> struct DefaultTargClass { int v = N; };
template<int N = default_targ_sizeof()> struct DefaultTargSizeof { int v[N]; };
constexpr bool noexcept_spec_cond() { return true; } // + noexcept_spec_cond
template<class T> void noexcept_spec_fn() noexcept(noexcept_spec_cond()) {}
// A dependent operand, resolved when the specification is instantiated: by
// a call, and by a noexcept query in an evaluated context. Nothing needs
// the specification of noexcept_unneeded_fn<int>.
constexpr bool noexcept_dep_cond(int) { return true; } // + noexcept_dep_cond
template<class T> void noexcept_dep_fn() noexcept(noexcept_dep_cond(T())) {}
constexpr bool noexcept_query_cond(int) { return true; } // + noexcept_query_cond
template<class T> void noexcept_query_fn() noexcept(noexcept_query_cond(T())) {}
bool use_noexcept_query() { return noexcept(noexcept_query_fn<int>()); }
constexpr bool noexcept_unneeded_cond(int) { return true; } // - noexcept_unneeded_cond
template<class T> void noexcept_unneeded_fn() noexcept(noexcept_unneeded_cond(T())) {}
extern template void noexcept_unneeded_fn<int>();
void use_default_targs() {
    (void)default_targ_fn(); (void)default_targ_ptr();
    DefaultTargClass<> c; (void)c;
    (void)sizeof(DefaultTargSizeof<>);
    noexcept_spec_fn<int>();
    noexcept_dep_fn<int>();
}

// A value-dependent cast leaves the uses of the inner default argument for
// later. The outer default argument first uses it in a discarded statement.
// When the outer argument is used again, only the function is used. The
// parameter that identified the inner argument is never read (WP-6439).
namespace cast_default {
template<int N> int supply_default() { return N; } // + supply_default
template<int N> struct Inner {
    Inner(int, int kept_parameter = supply_default<N>()) {} // - kept_parameter
};
template<int I> void check() { (void)(Inner<1>)(I); }
template<int N> struct Outer {
    Outer(int, int = (Inner<N>(0), 0)) {}
};
void use() {
    if constexpr (false) (void)Outer<1>(0);
    (void)Outer<1>(0);
}
}
