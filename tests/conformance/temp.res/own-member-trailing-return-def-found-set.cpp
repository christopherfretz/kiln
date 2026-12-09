// [basic.scope.class]/2, [class.mem.general]/7, [temp.res] (WP-4920):
// Own-member-only dependent member references in a non-complete-class context
// (trailing return types using implicit `g(1)`, explicit `this->g(1)`, or
// implicit member template-id `gt<int>(1)` with no `using` declarations and no
// dependent bases) bind only to the overloads declared before the trailing
// return type, while complete-class contexts (member function bodies and
// default member initializers) see overloads declared later in the class body.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20

template<class T> struct XAfter {
    char g(double) const;
    short g(const char*) const;
    template<class U> char gt(double) const;
    template<class U> short gt(const char*) const;
    auto f_impl() const -> decltype(g(1));
    auto f_expl() const -> decltype(this->g(1));
    auto f_tid() const -> decltype(gt<int>(1));
    constexpr auto body_impl() const { return sizeof(decltype(g(1))); }
    constexpr auto body_expl() const { return sizeof(decltype(this->g(1))); }
    constexpr auto body_tid() const { return sizeof(decltype(gt<int>(1))); }
    int dmi_impl = sizeof(decltype(g(1)));
    int dmi_expl = sizeof(decltype(this->g(1)));
    long long g(int) const;
    template<class U> long long gt(int) const;
};

template<class T> struct XBefore {
    char g(double) const;
    short g(const char*) const;
    long long g(int) const;
    template<class U> char gt(double) const;
    template<class U> short gt(const char*) const;
    template<class U> long long gt(int) const;
    auto f_impl() const -> decltype(g(1));
    auto f_expl() const -> decltype(this->g(1));
    auto f_tid() const -> decltype(gt<int>(1));
    constexpr auto body_impl() const { return sizeof(decltype(g(1))); }
    constexpr auto body_expl() const { return sizeof(decltype(this->g(1))); }
    constexpr auto body_tid() const { return sizeof(decltype(gt<int>(1))); }
    int dmi_impl = sizeof(decltype(g(1)));
    int dmi_expl = sizeof(decltype(this->g(1)));
};

static_assert(sizeof(XAfter<int>{}.f_impl()) == sizeof(char));
static_assert(sizeof(XAfter<int>{}.f_expl()) == sizeof(char));
static_assert(sizeof(XAfter<int>{}.f_tid()) == sizeof(char));
static_assert(XAfter<int>{}.body_impl() == sizeof(long long));
static_assert(XAfter<int>{}.body_expl() == sizeof(long long));
static_assert(XAfter<int>{}.body_tid() == sizeof(long long));
static_assert(XAfter<int>{}.dmi_impl == sizeof(long long));
static_assert(XAfter<int>{}.dmi_expl == sizeof(long long));

static_assert(sizeof(XBefore<int>{}.f_impl()) == sizeof(long long));
static_assert(sizeof(XBefore<int>{}.f_expl()) == sizeof(long long));
static_assert(sizeof(XBefore<int>{}.f_tid()) == sizeof(long long));
static_assert(XBefore<int>{}.body_impl() == sizeof(long long));
static_assert(XBefore<int>{}.body_expl() == sizeof(long long));
static_assert(XBefore<int>{}.body_tid() == sizeof(long long));
static_assert(XBefore<int>{}.dmi_impl == sizeof(long long));
static_assert(XBefore<int>{}.dmi_expl == sizeof(long long));
