using info = decltype(^^int);
namespace n { enum class E { a }; struct S { enum F { b }; }; }
int c1() { using enum n::E; return (int)a; }
int c2() { using enum [: ^^n::E :]; return (int)a; }
int c3() { using enum [: ^^n::S::F :]; return (int)b; }
template<class T> int c4() { using enum [: ^^n::E :]; return (int)a; }
int z = c4<int>();
