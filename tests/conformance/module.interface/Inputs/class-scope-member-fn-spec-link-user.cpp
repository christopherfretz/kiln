// Second importer of `csmfsl`.
import csmfsl;

int csmfsl_other() {
  O<char> oc;
  V<char>::I<int> vc;
  return oc.mt<int>() + oc.mt<double>() + oc.mt<long>() + csmfsl_preinst.mt<int>() + vc.vf() +
         vc.mf();
}
