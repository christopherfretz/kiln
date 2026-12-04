// Written references for repeated same-block `extern` variable declarations
// with substitution keys enabled: identical dump (WP-4390).
//@ written-refs: local-extern-var-same-block.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
void h() {
  extern int bx;
  extern int bx;
  (void)bx;
}
int bx;

int gx;
void h2() {
  extern int gx;
  extern int gx;
  (void)gx;
}

namespace N {
void h3() {
  extern int nx;
  extern int nx;
  (void)nx;
}
int nx;
}

void h4() {
  extern int mx;
  {
    extern int mx;
    extern int mx;
  }
  extern int mx;
  (void)mx;
}
int mx;

void h5() {
  extern int ax[];
  extern int ax[3];
  (void)ax;
}
int ax[3];
