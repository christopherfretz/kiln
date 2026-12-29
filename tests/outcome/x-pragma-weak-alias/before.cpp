extern "C" void f() {}
extern "C" void h() {}
extern "C" void g();
#pragma weak kept = f
#pragma weak changed = f
#pragma weak later = last
extern "C" void last() {}
void mangled() {}
#pragma weak lost = mangled
