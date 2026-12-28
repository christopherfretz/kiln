// An array bound inside the operand of `sizeof` and `alignof` counts like
// any other read of a constant: a bound that some compiler does not know
// makes the array one of variable length there, and its size a number of
// run time. `//= name word` names the expected word of variable `name`.
// clang 19 and 22 run start-up code or guard the variable for `k1`, `k2`,
// `inner1`, `s1` to `s5`, `d1`, `d2`, `i1`, `t1`; g++ 13, 14 and 16.1 for
// `k3` (x86_64, C++17, -O0 and -O2; clang without `ops` and what follows,
// which it refuses). The rest are off the list for the same rule, whether
// or not one of them runs code.
#define WEAK __attribute__((weak))
extern const int k = 5;                                   //= k yes
struct W { template <class T> static const int v WEAK = 2; };
const int root = (int)__builtin_sqrt(4.0);                //= root other
constexpr int plain = 4;                                  //= plain yes

// A type in the operand.
int k1 = sizeof(char[W::v<int>]);                         //= k1 other
int k2 = sizeof(char[root]);                              //= k2 other
int *late() {
    extern const int k;
    static int k3 = sizeof(char[k]);                      //= k3 other
    return &k3;
}
int yes1 = sizeof(char[plain]);                           //= yes1 yes
int yes2 = sizeof(int[plain][plain + 1]);                 //= yes2 yes
int al1 = alignof(char[root]);                            //= al1 other
int al2 = alignof(char[plain]);                           //= al2 yes
int ptr1 = sizeof(char (*)[root]);                        //= ptr1 other
int ptr2 = sizeof(char (*)[plain]);                       //= ptr2 yes
int inner1 = sizeof(int[2][root]);                        //= inner1 other
int inner2 = sizeof(int[2][plain]);                       //= inner2 yes
int fun1 = sizeof(int (*)(int (*)[root]));                //= fun1 other
int fun2 = sizeof(int (*)(int (*)[plain]));               //= fun2 yes

// An expression in the operand: by a typedef, a reference, `decltype`,
// `__typeof__`, `*p` and an element.
int expressions() {
    typedef char A[W::v<int>];
    static int s1 = sizeof(A);                            //= s1 other
    A b;
    auto &r = b;
    static int s2 = sizeof(r);                            //= s2 other
    static int s3 = sizeof(decltype(b));                  //= s3 other
    static int s4 = sizeof(__typeof__(b));                //= s4 other
    static int s5 = sizeof(b);                            //= s5 other
    const int n = root;
    int d[3][n];
    static int d1 = sizeof(d[0]);                         //= d1 other
    static int d2 = sizeof(d) / sizeof(d[0]);             //= d2 other
    static int d3 = sizeof(d[0][0]);                      //= d3 yes
    char(*p)[W::v<int>] = nullptr;
    static int i1 = sizeof(*p);                           //= i1 other
    // The type of the variable itself, and through its name.
    static int(*own1)[root] = nullptr;                    //= own1 other
    static int(*own2)[plain] = nullptr;                   //= own2 yes
    static int via1 = sizeof(decltype(own1));             //= via1 other
    static int via2 = sizeof(decltype(own2));             //= via2 yes
    return s1 + s2 + s3 + s4 + s5 + d1 + d2 + d3 + i1 + via1 + via2;
}
template <int M> int in_template() {
    const int n = (int)__builtin_sqrt(4.0) + M;
    static int t1 = sizeof(char[n]);                      //= t1 other
    static int t2 = sizeof(char[M]);                      //= t2 yes
    return t1 + t2;
}
int instantiated = in_template<1>();                      //= instantiated other

// Where the language allows no array of variable length, every compiler
// needs the bound's value to go on: an object of static storage duration,
// a member, a template argument, an enumerator.
int ops[root];                                            //= ops yes
int count = sizeof(ops) / sizeof(ops[0]);                 //= count yes
struct S { char a[root]; };
int member1 = sizeof(S);                                  //= member1 yes
int member2 = sizeof(((S *)0)->a);                        //= member2 yes
extern int rows[][root];
int element = sizeof(rows[0]);                            //= element yes
template <class T> int argument() {
    static int a = sizeof(T);                             //= a yes
    return a;
}
int as_argument = argument<char[root]>();                 //= as_argument other
int enumerator() {
    enum { size = sizeof(char[root]) };
    static int e = size;                                  //= e yes
    return e;
}
