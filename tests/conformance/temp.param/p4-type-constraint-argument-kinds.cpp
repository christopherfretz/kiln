// [temp.param]/4, [temp.arg.nontype], [temp.arg.general]/1: each written
// argument of a type-constraint is checked against its concept's parameter
// where the constrained parameter is declared, once: its kind, and the
// conversion of a constant. One whose parameter's type depends on an
// argument before it waits only while that one is dependent. clang 19 and
// 22 give these errors (WP-6030).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 34:13 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 35:13 error "non-type template argument is not a constant expression"
//@ diag: 35:13 note "read of non-const variable 'runtime' is not allowed in a constant expression"
//@ diag: 31:5 note "declared here"
//@ diag: 36:13 error "template argument for non-type template parameter must be an expression"
//@ diag: 25:25 note "template parameter is declared here"
//@ diag: 37:16 error "template argument for template type parameter must be a type"
//@ diag: 26:26 note "template parameter is declared here"
//@ diag: 38:16 error "use of class template 'Box' requires template arguments"
//@ diag: 30:27 note "template is declared here"
//@ diag: 39:20 error "template argument for template template parameter must be a class template or type alias template"
//@ diag: 40:13 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 41:19 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 42:13 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 46:32 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
template <class T, char N> concept C = sizeof(T) >= N;
template <class T, class U> concept Type = sizeof(T) >= sizeof(U);
template <class T, template <class> class TT> concept Template = sizeof(TT<T>) >= 1;
template <class T, class U, U N> concept Typed = sizeof(T) >= N;
template <class T, char... N> concept Pack = sizeof(T) >= sizeof...(N);
template <class T> struct Box {};
int runtime;

// A type parameter, a pack, a parameter with a default argument.
template <C<300> T> void head(T);
template <C<runtime> T> void variable(T);
template <C<int> T> void type_for_value(T);
template <Type<1> T> void value_for_type(T);
template <Type<Box> T> void template_for_type(T);
template <Template<int> T> void type_for_template(T);
template <C<300>... Ts> void pack(Ts...);
template <Pack<1, 300, 2> T> void element(T);
template <C<300> T = int> struct Default;

// The type of the parameter is known once the arguments before it are.
template <class U, Typed<U, 300> T> void not_known(T);
template <class U, Typed<char, 300> T> void known(T);

