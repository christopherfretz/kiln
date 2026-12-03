extern "C" {
struct O {
  void f() {
#pragma weak wfn
#pragma redefine_extname rfn renamed_rfn
  }
  void g();
};
void wfn() {}
void rfn();
void call() { rfn(); }
}
