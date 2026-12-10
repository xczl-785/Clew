/** Same human-delivery lane as existing idle followups; never an authorization decision. */
export function canClaimPeerThread(state: {
  idle: boolean;
  stopping: boolean;
  claiming: boolean;
  queued: boolean;
  unknownInput: boolean;
  editing: boolean;
  cancelRequested: boolean;
  approval: boolean;
}) {
  return (
    state.idle &&
    !state.stopping &&
    !state.claiming &&
    !state.queued &&
    !state.unknownInput &&
    !state.editing &&
    !state.cancelRequested &&
    !state.approval
  );
}
