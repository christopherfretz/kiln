// [temp.dep.expr], [expr.ref]/4, [temp.res] (WP-4921):
// A member access through a pointer or reference to the current instantiation
// inside its own class definition (data member declared type, trailing return
// type, member alias, static constexpr initializer, nested class) that
// resolved to a definition-time found set (dependent using-declarations, own
// members, or non-dependent base members when the class has no dependent
// bases) is rebuilt at instantiation without requiring the specialization to
// be complete yet.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20

struct RetM {
    char fn(double) const;
    long long val;
    template<class U> U ft(double) const;
    template<class U> static constexpr U vt = 1;
};

struct RetP {
    long long fn(int) const;
    template<class U> long long ft(int) const;
};

struct CvBase {
    char fn(int);
    long long fn(int) const;
};

struct NonDepBase {
    char fn(double) const;
    long long fn(int) const;
    template<class U> U ft(U) const;
};

struct ProtNonDepBase {
protected:
    char fn(double) const;
    long long fn(int) const;
};

struct DepOther {
    short fn(int) const;
};

// 1. Two dependent usings before member accesses: ->, ., const X*, const X&,
//    explicit X<M, P>, field declared type, trailing return, alias, static constexpr.
template<class M, class P>
struct TwoUsings : M, P {
    using M::fn;
    using P::fn;
    decltype(((TwoUsings*)nullptr)->fn(1)) z_arrow = 0;
    decltype((*(TwoUsings*)nullptr).fn(1)) z_dot = 0;
    decltype(((const TwoUsings*)nullptr)->fn(1)) z_carrow = 0;
    decltype((*(const TwoUsings*)nullptr).fn(1)) z_cdot = 0;
    decltype(((TwoUsings<M, P>*)nullptr)->fn(1)) z_expl_arrow = 0;
    decltype((*(TwoUsings<M, P>*)nullptr).fn(1)) z_expl_dot = 0;
    auto tr() -> decltype(((TwoUsings*)nullptr)->fn(1));
    using Alias = decltype(((TwoUsings*)nullptr)->fn(1));
    static constexpr int v = sizeof(((TwoUsings*)nullptr)->fn(1));
};

static_assert(sizeof(TwoUsings<RetM, RetP>::z_arrow) == sizeof(long long));
static_assert(sizeof(TwoUsings<RetM, RetP>::z_dot) == sizeof(long long));
static_assert(sizeof(TwoUsings<RetM, RetP>::z_carrow) == sizeof(long long));
static_assert(sizeof(TwoUsings<RetM, RetP>::z_cdot) == sizeof(long long));
static_assert(sizeof(TwoUsings<RetM, RetP>::z_expl_arrow) == sizeof(long long));
static_assert(sizeof(TwoUsings<RetM, RetP>::z_expl_dot) == sizeof(long long));
static_assert(sizeof(((TwoUsings<RetM, RetP>*)nullptr)->tr()) == sizeof(long long));
static_assert(sizeof(TwoUsings<RetM, RetP>::Alias) == sizeof(long long));
static_assert(TwoUsings<RetM, RetP>::v == sizeof(long long));

// 2. Const vs non-const overload selection through X* and const X*.
template<class M>
struct CvSelect : M {
    using M::fn;
    decltype(((CvSelect*)nullptr)->fn(1)) z_mut = 0;
    decltype(((const CvSelect*)nullptr)->fn(1)) z_const = 0;
    decltype((*(CvSelect*)nullptr).fn(1)) z_dot_mut = 0;
    decltype((*(const CvSelect*)nullptr).fn(1)) z_dot_const = 0;
};

static_assert(sizeof(CvSelect<CvBase>::z_mut) == sizeof(char));
static_assert(sizeof(CvSelect<CvBase>::z_const) == sizeof(long long));
static_assert(sizeof(CvSelect<CvBase>::z_dot_mut) == sizeof(char));
static_assert(sizeof(CvSelect<CvBase>::z_dot_const) == sizeof(long long));

// 3. Variadic pack using-declaration: non-empty pack and empty pack + own member.
template<class... Ms>
struct PackUsings : Ms... {
    using Ms::fn...;
    decltype(((PackUsings*)nullptr)->fn(1)) z = 0;
    decltype((*(PackUsings*)nullptr).fn(1)) zd = 0;
};

static_assert(sizeof(PackUsings<RetM, RetP>::z) == sizeof(long long));
static_assert(sizeof(PackUsings<RetM, RetP>::zd) == sizeof(long long));

template<class... Ms>
struct PackWithOwn : Ms... {
    using Ms::fn...;
    short fn(long) const;
    decltype(((PackWithOwn*)nullptr)->fn(1L)) z = 0;
};

static_assert(sizeof(PackWithOwn<>::z) == sizeof(short));
static_assert(sizeof(PackWithOwn<RetM, RetP>::z) == sizeof(short));

// 4. Mix of dependent using and own member: own declared before vs after.
template<class M>
struct MixBefore : M {
    short fn(int) const;
    using M::fn;
    decltype(((MixBefore*)nullptr)->fn(1)) z_int = 0;
    decltype(((MixBefore*)nullptr)->fn(1.0)) z_dbl = 0;
};

static_assert(sizeof(MixBefore<RetM>::z_int) == sizeof(short));
static_assert(sizeof(MixBefore<RetM>::z_dbl) == sizeof(char));

template<class M>
struct MixAfter : M {
    using M::fn;
    decltype(((MixAfter*)nullptr)->fn(1)) z_before_own = 0;
    constexpr int body_sz() const { return sizeof(((MixAfter*)nullptr)->fn(1)); }
    int dmi_sz = sizeof(((MixAfter*)nullptr)->fn(1));
    short fn(int) const;
};

static_assert(sizeof(MixAfter<RetM>::z_before_own) == sizeof(char));
static_assert(MixAfter<RetM>{}.body_sz() == sizeof(short));
static_assert(MixAfter<RetM>{}.dmi_sz == sizeof(short));

// 5. Data member, member function template, and member variable template via using.
template<class M, class P>
struct DataAndTemplates : M, P {
    using M::val;
    using M::ft;
    using P::ft;
    using M::vt;
    decltype(((DataAndTemplates*)nullptr)->val) z_val = 0;
    decltype((*(DataAndTemplates*)nullptr).val) z_val_dot = 0;
    decltype(((DataAndTemplates*)nullptr)->template ft<short>(1)) z_ft_int = 0;
    decltype(((DataAndTemplates*)nullptr)->template ft<short>(1.0)) z_ft_dbl = 0;
    decltype(((DataAndTemplates*)nullptr)->template vt<short>) z_vt = 0;
};

static_assert(sizeof(DataAndTemplates<RetM, RetP>::z_val) == sizeof(long long));
static_assert(sizeof(DataAndTemplates<RetM, RetP>::z_val_dot) == sizeof(long long));
static_assert(sizeof(DataAndTemplates<RetM, RetP>::z_ft_int) == sizeof(long long));
static_assert(sizeof(DataAndTemplates<RetM, RetP>::z_ft_dbl) == sizeof(short));
static_assert(sizeof(DataAndTemplates<RetM, RetP>::z_vt) == sizeof(short));

// 6. Qualified current-instantiation access, nested class, own overloads,
//    own member function template, and non-dependent base overloads (public & protected).
template<class M>
struct QualAndNested : M {
    using M::fn;
    decltype(((QualAndNested*)nullptr)->QualAndNested::fn(1)) z_qual = 0;
    struct Inner {
        decltype(((QualAndNested*)nullptr)->fn(1)) z_inner = 0;
    };
};

static_assert(sizeof(QualAndNested<RetP>::z_qual) == sizeof(long long));
static_assert(sizeof(QualAndNested<RetP>::Inner::z_inner) == sizeof(long long));

template<class T>
struct OwnOverloads {
    char fn(double) const;
    long long fn(int) const;
    template<class U> U ft(U) const;
    decltype(((OwnOverloads*)nullptr)->fn(1)) z_fn = 0;
    decltype(((OwnOverloads*)nullptr)->template ft<short>(1)) z_ft = 0;
};

static_assert(sizeof(OwnOverloads<int>::z_fn) == sizeof(long long));
static_assert(sizeof(OwnOverloads<int>::z_ft) == sizeof(short));

template<class T>
struct FromNonDepBase : NonDepBase {
    decltype(((FromNonDepBase*)nullptr)->fn(1)) z_fn = 0;
    decltype(((FromNonDepBase*)nullptr)->template ft<short>(1)) z_ft = 0;
};

static_assert(sizeof(FromNonDepBase<int>::z_fn) == sizeof(long long));
static_assert(sizeof(FromNonDepBase<int>::z_ft) == sizeof(short));

template<class T>
struct FromProtNonDepBase : ProtNonDepBase {
    decltype(((FromProtNonDepBase*)nullptr)->fn(1)) z_fn = 0;
};

static_assert(sizeof(FromProtNonDepBase<int>::z_fn) == sizeof(long long));

template<class M>
struct NonDepUsingWithDepBase : NonDepBase, M {
    using NonDepBase::fn;
    decltype(((NonDepUsingWithDepBase*)nullptr)->fn(1)) z_using = 0;
    decltype(((NonDepUsingWithDepBase*)nullptr)->NonDepBase::fn(1)) z_qual = 0;
};

static_assert(sizeof(NonDepUsingWithDepBase<DepOther>::z_using) == sizeof(long long));
static_assert(sizeof(NonDepUsingWithDepBase<DepOther>::z_qual) == sizeof(long long));
