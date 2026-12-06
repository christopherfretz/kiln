namespace N { struct X {}; }
template<class T> concept HasBar = requires(T t) { bar(t); };

template<class T> struct Leaf { bool b = HasBar<T>; };
template<class T> struct UserLeaf { bool b = HasBar<T>; constexpr UserLeaf() {} };
template<class T> struct UserMember { UserLeaf<T> i; };
template<class T> struct UserMiddle {
    UserMember<T> i;
    constexpr UserMiddle() {}
};
template<class T> struct UserOuter { UserMiddle<T> i; };

template<class T> struct Base : Leaf<T> {};
template<class T> struct BaseMember { Base<T> i; };
template<class T> struct ParenInit { Leaf<T> i; constexpr ParenInit() : i() {} };
template<class T> struct ListInit { Leaf<T> i; constexpr ListInit() : i{} {} };
template<class T> struct Anonymous { struct { Leaf<T> i; }; };

template<class T> struct WrittenLeaf {
    bool b;
    constexpr WrittenLeaf() : b(HasBar<T>) {}
};
template<class T> struct BodyLeaf {
    bool b = false;
    constexpr BodyLeaf() { b = HasBar<T>; }
};
template<class I> struct Member { I i; };
template<class T> struct TwoMembers { WrittenLeaf<T> written; BodyLeaf<T> body; };

template<class T> concept UserProvided = UserMember<T>().i.b;
template<class T> concept UserChain = UserOuter<T>().i.i.i.b;
template<class T> concept DirectBase = static_cast<const Leaf<T>&>(Base<T>()).b;
template<class T> concept NestedBase = static_cast<const Leaf<T>&>(BaseMember<T>().i).b;
template<class T> concept Parens = ParenInit<T>().i.b;
template<class T> concept Braces = ListInit<T>().i.b;
template<class T> concept AnonymousMember = Anonymous<T>().i.b;
template<class T> concept ChildInitializer = Member<WrittenLeaf<T>>().i.b;
template<class T> concept ChildBody = Member<BodyLeaf<T>>().i.b;
template<class T> concept TwoSources = TwoMembers<T>().body.b;

template<class T> struct StableLeaf { bool b = true; constexpr StableLeaf() {} };
template<class T> struct StableOuter : StableLeaf<T> {};
template<class T> concept Stable = static_cast<const StableLeaf<T>&>(StableOuter<T>()).b;
template<class T> concept Unevaluated = requires { UserOuter<T>(); ParenInit<T>(); };

#ifdef PROOF
namespace N { void bar(X); }
constexpr bool expected = true;
#else
constexpr bool expected = false;
#endif
static_assert(UserProvided<N::X> == expected && UserChain<N::X> == expected);
static_assert(DirectBase<N::X> == expected && NestedBase<N::X> == expected);
static_assert(Parens<N::X> == expected && Braces<N::X> == expected);
static_assert(AnonymousMember<N::X> == expected);
static_assert(ChildInitializer<N::X> == expected && ChildBody<N::X> == expected);
static_assert(TwoSources<N::X> == expected);
static_assert(Stable<N::X> && Unevaluated<N::X>);
