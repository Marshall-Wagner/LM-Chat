import { useEffect, useState } from 'react';

/** What is being waited for, and for how long. */
export default function Status({ label, since }: { label: string; since: number }) {
  const [now, setNow] = useState(since);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, []);
  return (
    <>
      <span className="pending-dot" />
      {label}… <span aria-hidden="true">{Math.max(0, Math.floor((now - since) / 1000))} s</span>
    </>
  );
}
