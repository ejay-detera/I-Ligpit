import { useEffect, useRef } from "react";
import { listen } from "@tauri-apps/api/event";
import * as THREE from "three";
import { createSnappyRig, SnappyPose } from "./snappyModel";

interface SnappyCanvas3DProps {
  pose: SnappyPose;
  patrolDir: number;
  reducedMotion: boolean;
  hidden: boolean;
  onWebglFallback: () => void;
}

export function SnappyCanvas3D({
  pose,
  patrolDir,
  reducedMotion,
  hidden,
  onWebglFallback,
}: SnappyCanvas3DProps) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const poseRef = useRef<SnappyPose>(pose);
  const patrolDirRef = useRef<number>(patrolDir);
  const stateStartRef = useRef<number>(performance.now());
  const gazeRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 });
  const hiddenRef = useRef(hidden);
  const reducedRef = useRef(reducedMotion);
  const fallbackRef = useRef(onWebglFallback);

  useEffect(() => {
    patrolDirRef.current = patrolDir;
  }, [patrolDir]);

  useEffect(() => {
    if (poseRef.current !== pose) {
      poseRef.current = pose;
      stateStartRef.current = performance.now();
    }
  }, [pose]);

  useEffect(() => {
    hiddenRef.current = hidden;
  }, [hidden]);

  useEffect(() => {
    reducedRef.current = reducedMotion;
  }, [reducedMotion]);

  useEffect(() => {
    fallbackRef.current = onWebglFallback;
  }, [onWebglFallback]);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({
        alpha: true,
        antialias: true,
        powerPreference: "low-power",
      });
    } catch {
      fallbackRef.current();
      return;
    }

    const canvas = renderer.domElement;
    canvas.className = "snappy-canvas";
    canvas.setAttribute("aria-hidden", "true");
    renderer.setClearColor(0x000000, 0);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    renderer.setSize(host.clientWidth || 104, host.clientHeight || 110, false);
    host.appendChild(canvas);

    const handleContextLost = (e: Event) => {
      e.preventDefault();
      fallbackRef.current();
    };
    canvas.addEventListener("webglcontextlost", handleContextLost, false);

    const scene = new THREE.Scene();
    const camera = new THREE.PerspectiveCamera(
      34,
      (host.clientWidth || 104) / (host.clientHeight || 110),
      0.1,
      20,
    );
    // Align feet soles flush with the bottom edge of the 110px transparent window
    camera.position.set(0, 0.14, 4.46);

    const ambient = new THREE.AmbientLight(0xffffff, 1.28);
    const key = new THREE.DirectionalLight(0xfffaf2, 1.5);
    key.position.set(2.4, 3.8, 4.4);
    const fill = new THREE.DirectionalLight(0xcfe2ff, 0.65);
    fill.position.set(-2.6, 0.9, 2.6);
    const rim = new THREE.DirectionalLight(0xeef5ff, 0.95);
    rim.position.set(-1.6, 2.8, -3.4);
    scene.add(ambient, key, fill, rim);

    const rig = createSnappyRig();
    rig.root.scale.setScalar(0.92);
    scene.add(rig.root);

    const unlistenGaze = listen<{ x: number; y: number }>("snapshelf://mascot-gaze", (e) => {
      gazeRef.current = { x: e.payload.x, y: e.payload.y };
    });

    const onPointerMove = (e: PointerEvent) => {
      const rect = host.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      gazeRef.current = {
        x: Math.max(-1, Math.min(1, ((e.clientX - rect.left) / rect.width) * 2 - 1)),
        y: Math.max(-1, Math.min(1, ((e.clientY - rect.top) / rect.height) * 2 - 1)),
      };
    };
    window.addEventListener("pointermove", onPointerMove);

    let rafId = 0;
    let lastDrawMs = 0;
    const startMs = performance.now();

    const drawFrame = (nowMs: number) => {
      const elapsed = (nowMs - startMs) / 1000;
      const stateAge = (nowMs - stateStartRef.current) / 1000;
      rig.update(
        elapsed,
        poseRef.current,
        gazeRef.current.x,
        gazeRef.current.y,
        stateAge,
        patrolDirRef.current,
      );
      renderer.render(scene, camera);
      lastDrawMs = nowMs;
    };

    // Always render initial pose cleanly even when reduced-motion / sleeping
    drawFrame(startMs);

    const loop = (nowMs: number) => {
      rafId = window.requestAnimationFrame(loop);
      if (hiddenRef.current || document.hidden) return;
      if (reducedRef.current) return;

      const curPose = poseRef.current;
      const highFps =
        curPose === "patrol" ||
        curPose === "dragged" ||
        curPose === "falling" ||
        curPose === "landing" ||
        curPose === "drop_ready" ||
        curPose === "scanning" ||
        curPose === "sorted" ||
        curPose === "duplicate" ||
        nowMs - stateStartRef.current < 1500;
      const targetInterval = curPose === "sleeping" ? 250 : highFps ? 16 : 42;
      if (nowMs - lastDrawMs >= targetInterval) {
        drawFrame(nowMs);
      }
    };
    rafId = window.requestAnimationFrame(loop);

    return () => {
      window.cancelAnimationFrame(rafId);
      window.removeEventListener("pointermove", onPointerMove);
      void unlistenGaze.then((fn) => fn());
      canvas.removeEventListener("webglcontextlost", handleContextLost, false);
      rig.dispose();
      renderer.dispose();
      if (canvas.parentNode === host) {
        host.removeChild(canvas);
      }
    };
  }, []);

  return <div ref={hostRef} className="snappy-canvas-host" />;
}
