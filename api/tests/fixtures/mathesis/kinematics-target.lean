import Std

def wishpool_target_prop : Prop :=
  ∀ u v : Int, (u + v).natAbs = u.natAbs + v.natAbs
