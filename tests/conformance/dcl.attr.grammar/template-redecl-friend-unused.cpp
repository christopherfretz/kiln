// `unused` on a declaration of a class template or of a class in a template
// that is not its definition: a variable of a specialization is not reported
// as unused. A friend template declared in a templated class does not give it
// (clang 22, 19 and g++ alike). spec/sema-templates.md "Attributes of a
// specialization" (WP-5800).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wall
//@ strict-diags
//@ diag: 63:30 warning "unused variable 'friend_in_template'"
//@ diag: 64:35 warning "unused variable 'friend_in_partial'"
//@ diag: 65:35 warning "unused variable 'friend_in_nested'"
#define UNUSED __attribute__((unused))
// A friend template of a templated class.
template <class U> struct Template {
  template <class T> struct S;
  template <class T> friend struct UNUSED S;
  template <class T> struct S { U i; };
};
template <class U> struct Partial;
template <class U> struct Partial<U *> {
  template <class T> struct S;
  template <class T> friend struct UNUSED S;
  template <class T> struct S { U i; };
};
template <class U> struct Outer {
  struct Nested {
    template <class T> struct S;
    template <class T> friend struct UNUSED S;
    template <class T> struct S { U i; };
  };
};

// No friend.
template <class T> struct UNUSED First;
template <class T> struct First { T i; };
template <class T> struct Middle;
template <class T> struct UNUSED Middle;
template <class T> struct Middle { T i; };
template <class U> struct Members {
  template <class T> struct UNUSED In;
  template <class T> struct In { T i; };
  template <class T> struct UNUSED Out;
  struct UNUSED Class;
};
template <class U> template <class T> struct Members<U>::Out { T i; };
template <class U> struct Members<U>::Class { U i; };

// A friend: the first declaration, or the definition in the same class.
struct F { template <class T> friend struct UNUSED FirstFriend; };
template <class T> struct FirstFriend { T i; };
struct Class {
  template <class T> struct In;
  template <class T> friend struct UNUSED In;
  template <class T> struct In { T i; };
};
template <class U> struct MemberClass {
  struct S;
  friend struct UNUSED S;
  struct S { U i; };
};
void use() {
  Template<int>::S<long>     friend_in_template;
  Partial<int *>::S<long>         friend_in_partial;
  Outer<int>::Nested::S<long>     friend_in_nested;
  First<int> first;
  Middle<int> middle;
  Members<int>::In<int> member_in;
  Members<int>::Out<int> member_out;
  Members<int>::Class member_class;
  FirstFriend<int> first_friend;
  Class::In<int> friend_in_class;
  MemberClass<int>::S friend_member_class;
}
