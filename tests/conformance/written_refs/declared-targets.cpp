// A targeting name identifies both its earlier entity and the declaration
// being written. The parser API test uses these marked token locations.
//@ std: c++20

namespace legacy {
int /*target:q*/q();
int /*target:alias-q*/alias_q();
int /*target:fr*/fr(int);
template<class T> int /*target:kf*/kf(T) { return 0; }
template<class T> int /*target:kv*/kv = 7;
template<class T> struct /*target:KT*/KT {
  static int /*target:KT-m*/m();
  template<class U> static int /*target:KT-tm*/tm(U);
  struct Nested;
};
struct /*target:S*/S {
  static int /*target:S-m*/m();
  static int /*target:S-data*/data;
  struct /*target:Nested*/Nested;
};
struct /*target:Forward*/Forward;
enum class /*target:E*/E : int;
extern int /*target:v*/v;
int /*target:plain-q*/plain_q();
extern int /*target:plain-v*/plain_v;
}

int /*qual*/legacy::/*ref:function-definition*/q() { return 0; }
extern template int /*qual*/legacy::/*ref:extern-function-instantiation-id*/kf<int>(int);
template int /*qual*/legacy::/*ref:function-instantiation-id*/kf<int>(int);
extern template int /*qual*/legacy::/*ref:extern-function-instantiation-deduced*/kf(short);
template int /*qual*/legacy::/*ref:function-instantiation-deduced*/kf(short);
template int /*qual*/legacy::/*ref:variable-instantiation*/kv<int>;
template struct /*qual*/legacy::/*ref:class-instantiation*/KT<int>;
template<class T> int legacy::/*qual*/KT<T>::/*ref:class-template-member-definition*/m() { return 1; }
template int legacy::/*qual*/KT<long>::/*ref:member-instantiation*/m();
template<> struct /*qual*/legacy::/*ref:explicit-class-specialization*/KT<char> {};
template<class T> struct /*qual*/legacy::/*ref:partial-class-specialization*/KT<T*> {};
template<> int /*qual*/legacy::/*ref:function-specialization*/kf<double>(double) { return 2; }
template<> template<> int legacy::/*qual*/KT<unsigned>::/*ref:member-template-specialization*/tm<long>(long) { return 2; }

struct FunctionFriend { friend int /*qual*/legacy::/*ref:friend-function*/fr(int); };
template<class T> struct TemplateOwner { friend int /*qual*/legacy::/*ref:friend-template-owner*/fr(int); };
struct GlobalFriend { friend int ::/*qual*/legacy::/*ref:friend-global-function*/fr(int); };
struct ClassFriend { friend struct /*qual*/legacy::/*ref:friend-class*/S; };
struct MemberFriend { friend int legacy::/*qual*/S::/*ref:friend-member*/m(); };
template<class T> struct DependentMemberFriend { friend int legacy::/*qual*/KT<T>::/*ref:dependent-friend-member*/m(); };
template<class T> struct DependentFunctionFriend { friend int /*qual*/legacy::/*ref:dependent-friend-function*/fr(T); };
template<class T> struct DependentTemplateFriend { friend int /*qual*/legacy::/*ref:dependent-friend-template-id*/kf<T>(T); };
struct TemplateFriend { template<class T> friend int /*qual*/legacy::/*ref:friend-function-template*/kf(T); };
struct SpecializationFriend { friend int /*qual*/legacy::/*ref:friend-explicit-template-id*/kf<int>(int); };
struct ClassTemplateFriend { template<class T> friend struct /*qual*/legacy::/*ref:friend-class-template*/KT; };
struct ClassSpecializationFriend { friend struct /*qual*/legacy::/*ref:friend-class-specialization*/KT<int>; };
template<class T> struct DependentClassFriend { friend struct legacy::/*qual*/KT<T>::/*ref:friend-class-dependent-member*/Nested; };
struct TypeFriend { friend /*qual*/legacy::/*ref:friend-class-simple-type*/S; };
struct TemplateTypeFriend { friend /*qual*/legacy::/*ref:friend-class-template-type*/KT<short>; };
template<class T> struct DependentTypeFriend { friend typename legacy::/*qual*/KT<T>::/*ref:friend-class-dependent-type*/Nested; };
legacy::S /*target:returns-class*/returns_class();
struct ReturnTypeFriend {
  friend legacy::/*return-use*/S /*ref:friend-returning-class*/returns_class();
};

int legacy::/*qual*/S::/*ref:member-definition*/m() { return 3; }
int legacy::/*qual*/S::/*ref:static-member-definition*/data = 3;
struct /*qual*/legacy::/*ref:class-head*/Forward {};
struct legacy::/*qual*/S::/*ref:nested-class-head*/Nested {};
enum class /*qual*/legacy::/*ref:enum-head*/E : int { zero };
int /*qual*/legacy::/*ref:variable-definition*/v = 3;

namespace alias = legacy;
int /*qual*/alias::/*ref:alias-function-definition*/alias_q() { return 0; }
template int /*qual*/alias::/*ref:alias-function-instantiation-id*/kf<unsigned>(unsigned);
struct AliasFriend { friend int /*qual*/alias::/*ref:alias-friend-function*/fr(int); };
template<> struct /*qual*/alias::/*ref:alias-explicit-class-specialization*/KT<float> {};

namespace via_directive {
namespace holder {
namespace legacy {
int /*target:udir-q*/q();
int /*target:udir-fr*/fr(int);
template<class T> int /*target:udir-kf*/kf(T) { return 0; }
template<class T> struct /*target:udir-KT*/KT {};
}
}
using namespace holder;
int /*qual*/legacy::/*ref:udir-function-definition*/q() { return 0; }
template int /*qual*/legacy::/*ref:udir-function-instantiation-id*/kf<int>(int);
struct DirectiveFriend { friend int /*qual*/legacy::/*ref:udir-friend-function*/fr(int); };
template<> struct /*qual*/legacy::/*ref:udir-explicit-class-specialization*/KT<float> {};
}

namespace exposed { using namespace legacy; }
template<> struct /*qual*/exposed::/*ref:terminal-udir-class-specialization*/KT<long double> {};

namespace legacy {
template int /*ref:unqualified-function-instantiation*/kf<bool>(bool);
template<> struct /*ref:unqualified-class-specialization*/KT<bool> {};
struct PlainFriend { friend int /*ref:unqualified-friend*/fr(int); };
int /*ref:unqualified-function-definition*/plain_q() { return 3; }
int /*ref:unqualified-variable-definition*/plain_v = 3;
}

namespace unqualified_controls {
int /*target:prototype*/f(int);
int /*ref:unqualified-function-prototype*/f(int);
extern int /*target:extern-var*/value;
extern int /*ref:unqualified-extern-variable*/value;
struct /*target:plain-class*/Forward;
struct /*ref:unqualified-class-definition*/Forward {};
enum class /*target:plain-enum*/Mode : int;
enum class /*ref:unqualified-enum-definition*/Mode : int { one };
template<class T> struct /*target:plain-template-class*/ForwardTemplate;
template<class T> struct /*ref:unqualified-class-template-definition*/ForwardTemplate {};
struct /*target:opaque-class*/Opaque;
struct /*ref:unqualified-class-forward*/Opaque;
enum class /*target:opaque-enum*/State : int;
enum class /*ref:unqualified-opaque-enum*/State : int;
using /*target:type-alias*/Alias = int;
using /*ref:unqualified-type-alias*/Alias = int;
typedef int /*target:typedef*/Typedef;
typedef int /*ref:unqualified-typedef*/Typedef;
using /*ref:alias-after-typedef*/Typedef = int;
typedef int /*ref:typedef-after-alias*/Alias;
template<class T> using /*target:alias-template*/AliasTemplate = T;
template<class U> using /*ref:unqualified-alias-template*/AliasTemplate = U;
template<class T> struct /*target:plain-class-friend*/ClassFriend;
struct UnqualifiedClassFriend {
  template<class T> friend struct /*ref:friend-class-unqualified-template*/ClassFriend;
};
int /*no-ref*/fresh(int);
}

namespace member_class_directives {
namespace legacy {
template<class T> struct KT { struct Nested {}; };
}
extern template struct legacy::/*qual*/KT<long>::/*ref:extern-member-class-instantiation*/Nested;
template struct legacy::/*qual*/KT<long>::/*ref:member-class-instantiation*/Nested;
}

namespace elaborated_tags {
struct WithMember {
  friend struct /*target:member-tag*/MemberTag;
  struct /*ref:elaborated-member-tag*/MemberTag *p;
};
struct WithVariable { friend struct /*target:variable-tag*/VariableTag; };
struct /*ref:elaborated-variable-tag*/VariableTag *p;
template<class> struct Box {};
struct WithArgument { friend struct /*target:argument-tag*/ArgumentTag; };
Box<struct /*ref:elaborated-argument-tag*/ArgumentTag *> box;
void local() {
  struct WithLocal { friend struct /*target:local-tag*/LocalTag; };
  struct /*ref:elaborated-local-tag*/LocalTag *p = nullptr;
  (void)p;
}
template<class T> struct WithDependentFriend {
  friend struct /*qual*/T::template /*ref:friend-class-dependent-template*/Member<int>;
};
struct FriendProvider { template<class> struct Member {}; };
WithDependentFriend<FriendProvider> dependent_friend;
}
