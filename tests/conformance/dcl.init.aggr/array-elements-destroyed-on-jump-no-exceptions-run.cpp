// [stmt.jump]/2: without exceptions too, a jump out of a braced array's
// later element destroys the elements initialized so far (WP-5995).
//@ expect: run
//@ std: c++20
//@ args: -fno-exceptions
//@ stdout: array 1/1 2/2
//@ stdout: call 1/1 2/2
//@ stdout: new 1/1 2/2
extern "C" int printf(const char*, ...);
int made, gone;
struct M {
  M() { ++made; }
  M(const M&) { ++made; }
  ~M() { ++gone; }
};
struct Y { M a; };
Y mk() { return Y{}; }
void array(bool k) { Y a[2] = {Y{Y{}}, ({ if (k) return; Y{}; })}; }
void call(bool k) { Y a[2] = {mk(), ({ if (k) return; Y{}; })}; }
void new_array(bool k) { delete[] new Y[2]{Y{Y{}}, ({ if (k) return; Y{}; })}; }
// Objects made/destroyed when the array is left and when it completes.
void run(const char* name, void (*p)(bool)) {
  made = gone = 0;
  p(true);
  printf("%s %d/%d ", name, made, gone);
  made = gone = 0;
  p(false);
  printf("%d/%d\n", made, gone);
}
int main() {
  run("array", array);
  run("call", call);
  run("new", new_array);
}
