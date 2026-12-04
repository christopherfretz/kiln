// [basic.stc.thread]/1, [basic.link]/6 (WP-4396): a block-scope
// `extern thread_local` refers to the namespace-scope thread-local variable
// (constant-initialized, dynamically-initialized, internal-linkage `static
// thread_local`, or defined in another translation unit), not a private
// zero-initialized local static TLS variable. Genuine block-scope
// `static thread_local` and `thread_local` remain independent local TLS
// variables.
//@ expect: run
//@ std: c++20
//@ args: -pthread
//@ unit: Inputs/block-extern-tls-def.cpp
extern "C" int pthread_create(unsigned long *, const void *, void *(*)(void *), void *);
extern "C" int pthread_join(unsigned long, void **);

int init_t2() { return 12; }
int init_t4() { return 30; }

int read_t1() {
  extern thread_local int t1;
  return t1;
}
int bump_t1() {
  extern thread_local int t1;
  t1 += 3;
  return t1;
}
thread_local int t1 = 4;

int read_t2() {
  extern thread_local int t2;
  return t2;
}
thread_local int t2 = init_t2();

static thread_local int t3 = 10;
int read_t3() {
  extern thread_local int t3;
  return t3;
}

static thread_local int t4 = init_t4();
int read_t4() {
  extern thread_local int t4;
  return t4;
}

int read_ext_const() {
  extern thread_local int ext_const;
  return ext_const;
}
int read_ext_dyn() {
  extern thread_local int ext_dyn;
  return ext_dyn;
}

int local_static_tls() {
  static thread_local int x = 100;
  return ++x;
}
int local_implicit_static_tls() {
  thread_local int x = 200;
  return ++x;
}

static int thread_ok = 0;

void *worker(void *) {
  if (read_t1() == 4 && bump_t1() == 7 && read_t1() == 7 && read_t2() == 12 && read_t3() == 10 &&
      read_t4() == 30 && read_ext_const() == 40 && read_ext_dyn() == 55 &&
      local_static_tls() == 101 && local_implicit_static_tls() == 201) {
    thread_ok = 1;
  }
  return nullptr;
}

int main() {
  if (read_t1() != 4) return 1;
  if (bump_t1() != 7) return 2;
  if (read_t1() != 7) return 3;
  if (read_t2() != 12) return 4;
  if (read_t3() != 10) return 5;
  if (read_t4() != 30) return 6;
  if (read_ext_const() != 40) return 7;
  if (read_ext_dyn() != 55) return 8;
  if (local_static_tls() != 101 || local_static_tls() != 102) return 9;
  if (local_implicit_static_tls() != 201 || local_implicit_static_tls() != 202) return 10;

  unsigned long th;
  pthread_create(&th, nullptr, worker, nullptr);
  pthread_join(th, nullptr);
  if (!thread_ok) return 11;
  if (read_t1() != 7) return 12;
  return 0;
}
