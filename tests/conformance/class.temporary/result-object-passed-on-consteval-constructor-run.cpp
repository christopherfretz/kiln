// [expr.const]/16, [class.temporary]/4, [dcl.init.general]/16.6.1: `Y{ce()}`
// with a constructor in `Y` and the value of an immediate invocation as its
// only element is that object. The value is stored without a constructor call
// at run time and has no bind of its own, so the braces must give it one: it
// is destroyed (+1) without having been counted as made. The same where one
// arm of a conditional operator is such a value, and where an instantiation
// makes the braces. An aggregate `Y` takes another path:
// result-object-passed-on-consteval-run.cpp (WP-5995).
//@ expect: run
//@ std: c++20
//@ skip(clang): never destroys the object that receives the value of an immediate invocation here
//@ stdout: (void)Y{ce()} 0/1
//@ stdout: take(Y{ce()}) 0/1
//@ stdout: take({Y{ce()}}) 0/1
//@ stdout: Y{Y{ce()}} 0/1
//@ stdout: Y{(ce())} 0/1
//@ stdout: Y{k ? ce() : mk()} 0/1
//@ stdout: Y{k ? ce() : mk()} 1/1
//@ stdout: take({Y{k ? mk() : ce()}}) 1/1
//@ stdout: take({Y{k ? mk() : ce()}}) 0/1
//@ stdout: discard<Y>() 0/1
//@ stdout: pass<Y>() 0/1
//@ stdout: choose<Y>(k) 0/1
//@ stdout: choose<Y>(k) 1/1
extern "C" int printf(const char*, ...);
int made, gone;
struct Y {
  int v;
  constexpr Y(int v) : v(v) { if (!__builtin_is_constant_evaluated()) ++made; }
  constexpr Y(const Y& o) : v(o.v) { if (!__builtin_is_constant_evaluated()) ++made; }
  constexpr ~Y() { if (!__builtin_is_constant_evaluated()) ++gone; }
};
consteval Y ce() { return Y(1); }
Y mk() { return Y(2); }
void take(Y) {}
// `T` is dependent: the braces are analyzed when the template is instantiated.
template <class T> void discard() { (void)T{ce()}; }
template <class T> void pass() { take(T{ce()}); }
template <class T> void choose(bool k) { (void)T{k ? ce() : mk()}; }
// Objects made and destroyed at run time.
#define F(...) made = gone = 0; { __VA_ARGS__; } printf("%s %d/%d\n", #__VA_ARGS__, made, gone);
#define F2(...) for (int i = 1; i >= 0; --i) { bool k = i; made = gone = 0; { __VA_ARGS__; } printf("%s %d/%d\n", #__VA_ARGS__, made, gone); }
int main() {
  F((void)Y{ce()})
  F(take(Y{ce()}))
  F(take({Y{ce()}}))
  F(Y{Y{ce()}})
  F(Y{(ce())})
  F2(Y{k ? ce() : mk()})
  F2(take({Y{k ? mk() : ce()}}))
  F(discard<Y>())
  F(pass<Y>())
  F2(choose<Y>(k))
}
