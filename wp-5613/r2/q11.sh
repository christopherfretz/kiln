while kill -0 $(cat q10.pid) 2>/dev/null; do sleep 3; done
S=$B/worktrees/wp-5613/crates/kiln_sema/src/written_keys.rs
python3 - <<'P'
p='$B/worktrees/wp-5613/crates/kiln_sema/src/written_keys.rs';s=open(p).read()
a='!stable || dependent || self.inst.fatal || self.diags.error_count() != s.errors;'; assert s.count(a)==1
open(p,'w').write(s.replace(a,'!stable || dependent || poisoned || self.inst.fatal || self.diags.error_count() != s.errors;'))
P
./cg.sh h.log test -p kiln_sema --lib written_keys
cp clean/crates/kiln_sema/src/written_keys.rs $S; touch $S; echo h-restored
./cg.sh t5.log test -p kiln_driver --test written_refs_partial_args
