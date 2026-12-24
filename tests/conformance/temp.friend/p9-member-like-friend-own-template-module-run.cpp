// [temp.friend]/9: a friend template constrained on a parameter of the
// enclosing class template stays a template of its own when a module's
// interface instantiated the class and its implementation unit declares a
// template of the namespace with an equal head (WP-6030).
//@ expect: run
//@ std: c++20
//@ module: mlf=Inputs/p9-member-like-friend-own-template.cppm
//@ unit: Inputs/p9-member-like-friend-own-template-impl.cpp
//@ stdout: 3 6
import mlf;
extern "C" int printf(const char *, ...);
int main() { printf("%d %d\n", friends(), sum()); }
