import * as THREE from "three";

export type SnappyPose =
  | "standing"
  | "patrol"
  | "sitting"
  | "dragged"
  | "falling"
  | "landing"
  | "drop_ready"
  | "scanning"
  | "sorted"
  | "needs_review"
  | "duplicate"
  | "sleeping";

const PALETTE = {
  body: 0x6ba5f7,
  outline: 0x233046,
  orangeTab: 0xf08b33,
  greenTab: 0x5dc28b,
  pinkCheek: 0xff9eab,
  white: 0xffffff,
};

function createRoundedRectShape(w: number, h: number, r: number): THREE.Shape {
  const hw = w / 2;
  const hh = h / 2;
  const s = new THREE.Shape();
  s.moveTo(-hw + r, -hh);
  s.lineTo(hw - r, -hh);
  s.quadraticCurveTo(hw, -hh, hw, -hh + r);
  s.lineTo(hw, hh - r);
  s.quadraticCurveTo(hw, hh, hw - r, hh);
  s.lineTo(-hw + r, hh);
  s.quadraticCurveTo(-hw, hh, -hw, hh - r);
  s.lineTo(-hw, -hh + r);
  s.quadraticCurveTo(-hw, -hh, -hw + r, -hh);
  return s;
}

function createDocShape(w: number, h: number, fold: number): THREE.Shape {
  const hw = w / 2;
  const hh = h / 2;
  const s = new THREE.Shape();
  s.moveTo(-hw, -hh);
  s.lineTo(hw, -hh);
  s.lineTo(hw, hh - fold);
  s.lineTo(hw - fold, hh);
  s.lineTo(-hw, hh);
  s.closePath();
  return s;
}

function createShadowTexture(): THREE.CanvasTexture | null {
  if (typeof document === "undefined") return null;
  const canvas = document.createElement("canvas");
  canvas.width = 128;
  canvas.height = 64;
  const ctx = canvas.getContext("2d");
  if (!ctx) return null;
  const grad = ctx.createRadialGradient(64, 32, 6, 64, 32, 58);
  grad.addColorStop(0, "rgba(18, 28, 44, 0.42)");
  grad.addColorStop(0.55, "rgba(18, 28, 44, 0.16)");
  grad.addColorStop(1, "rgba(18, 28, 44, 0)");
  ctx.save();
  ctx.scale(1, 0.5);
  ctx.fillStyle = grad;
  ctx.beginPath();
  ctx.arc(64, 64, 58, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
  return new THREE.CanvasTexture(canvas);
}

function addOutline(
  mesh: THREE.Mesh,
  material: THREE.Material,
  scaleX: number,
  scaleY: number,
  scaleZ: number,
): THREE.Mesh {
  const outline = new THREE.Mesh(mesh.geometry, material);
  outline.scale.set(scaleX, scaleY, scaleZ);
  mesh.add(outline);
  return outline;
}

export interface SnappyRig {
  root: THREE.Group;
  update: (
    elapsed: number,
    pose: SnappyPose,
    gazeX: number,
    gazeY: number,
    stateAge: number,
    patrolDir: number,
  ) => void;
  dispose: () => void;
}

export function createSnappyRig(): SnappyRig {
  const root = new THREE.Group();
  const bodyPivot = new THREE.Group();
  bodyPivot.position.set(0, -0.05, 0);
  root.add(bodyPivot);

  const geometries: THREE.BufferGeometry[] = [];
  const materials: THREE.Material[] = [];
  const textures: THREE.Texture[] = [];

  const trackGeo = <T extends THREE.BufferGeometry>(g: T): T => {
    geometries.push(g);
    return g;
  };
  const trackMat = <T extends THREE.Material>(m: T): T => {
    materials.push(m);
    return m;
  };

  // Soft grounded contact shadow beneath feet
  const shadowTex = createShadowTexture();
  let shadowMat: THREE.MeshBasicMaterial | null = null;
  let shadowMesh: THREE.Mesh | null = null;
  if (shadowTex) {
    textures.push(shadowTex);
    shadowMat = trackMat(
      new THREE.MeshBasicMaterial({
        map: shadowTex,
        transparent: true,
        opacity: 0.72,
        depthWrite: false,
      }),
    );
    const shadowGeo = trackGeo(new THREE.PlaneGeometry(1.9, 0.44));
    shadowMesh = new THREE.Mesh(shadowGeo, shadowMat);
    shadowMesh.rotation.x = -Math.PI / 2.2;
    shadowMesh.position.set(0, -1.25, 0.04);
    root.add(shadowMesh);
  }

  const outlineMat = trackMat(
    new THREE.MeshBasicMaterial({
      color: PALETTE.outline,
      side: THREE.BackSide,
    }),
  );

  const navyMat = trackMat(
    new THREE.MeshStandardMaterial({
      color: PALETTE.outline,
      roughness: 0.38,
      metalness: 0.05,
    }),
  );

  const bodyMat = trackMat(
    new THREE.MeshStandardMaterial({
      color: PALETTE.body,
      roughness: 0.4,
      metalness: 0.03,
    }),
  );

  const orangeMat = trackMat(
    new THREE.MeshStandardMaterial({
      color: PALETTE.orangeTab,
      roughness: 0.42,
      metalness: 0.03,
    }),
  );

  const greenMat = trackMat(
    new THREE.MeshStandardMaterial({
      color: PALETTE.greenTab,
      roughness: 0.42,
      metalness: 0.03,
    }),
  );

  const cheekMat = trackMat(
    new THREE.MeshBasicMaterial({
      color: PALETTE.pinkCheek,
    }),
  );

  const whiteMat = trackMat(
    new THREE.MeshStandardMaterial({
      color: PALETTE.white,
      roughness: 0.5,
      metalness: 0.0,
    }),
  );

  const whiteFlatMat = trackMat(
    new THREE.MeshBasicMaterial({
      color: PALETTE.white,
    }),
  );

  // Main rounded sky-blue folder body
  const bodyGeo = trackGeo(
    new THREE.ExtrudeGeometry(createRoundedRectShape(1.52, 1.54, 0.34), {
      depth: 0.72,
      bevelEnabled: true,
      bevelThickness: 0.14,
      bevelSize: 0.12,
      bevelSegments: 5,
      curveSegments: 16,
    }),
  );
  bodyGeo.center();
  const bodyMesh = new THREE.Mesh(bodyGeo, bodyMat);
  addOutline(bodyMesh, outlineMat, 1.075, 1.075, 1.095);
  bodyPivot.add(bodyMesh);

  // Horizontal dark waist seam across front and sides
  const beltGeo = trackGeo(new THREE.BoxGeometry(1.78, 0.085, 1.02));
  const beltMesh = new THREE.Mesh(beltGeo, navyMat);
  beltMesh.position.set(0, -0.34, 0.01);
  bodyPivot.add(beltMesh);

  // Top index tabs with independent follow-through pivot
  const tabsPivot = new THREE.Group();
  tabsPivot.position.set(-0.26, 0.9, 0);
  bodyPivot.add(tabsPivot);

  const orangeTabGeo = trackGeo(
    new THREE.ExtrudeGeometry(createRoundedRectShape(0.28, 0.32, 0.06), {
      depth: 0.24,
      bevelEnabled: true,
      bevelThickness: 0.05,
      bevelSize: 0.04,
      bevelSegments: 3,
      curveSegments: 8,
    }),
  );
  orangeTabGeo.center();
  const orangeTab = new THREE.Mesh(orangeTabGeo, orangeMat);
  orangeTab.position.set(-0.18, 0.07, 0);
  addOutline(orangeTab, outlineMat, 1.24, 1.22, 1.3);
  tabsPivot.add(orangeTab);

  const greenTabGeo = trackGeo(
    new THREE.ExtrudeGeometry(createRoundedRectShape(0.28, 0.48, 0.06), {
      depth: 0.24,
      bevelEnabled: true,
      bevelThickness: 0.05,
      bevelSize: 0.04,
      bevelSegments: 3,
      curveSegments: 8,
    }),
  );
  greenTabGeo.center();
  const greenTab = new THREE.Mesh(greenTabGeo, greenMat);
  greenTab.position.set(0.16, 0.16, 0);
  addOutline(greenTab, outlineMat, 1.24, 1.18, 1.3);
  tabsPivot.add(greenTab);

  // Face group
  const faceGroup = new THREE.Group();
  faceGroup.position.set(0, 0.24, 0.51);
  bodyPivot.add(faceGroup);

  const eyeGeo = trackGeo(new THREE.SphereGeometry(0.145, 20, 16));
  const glintGeo = trackGeo(new THREE.SphereGeometry(0.052, 12, 10));

  const leftEye = new THREE.Group();
  leftEye.position.set(-0.33, 0.08, 0);
  const leftEyeBall = new THREE.Mesh(eyeGeo, navyMat);
  leftEyeBall.scale.set(1, 1, 0.62);
  const leftGlint = new THREE.Mesh(glintGeo, whiteFlatMat);
  leftGlint.position.set(0.05, 0.055, 0.085);
  leftEye.add(leftEyeBall, leftGlint);

  const rightEye = new THREE.Group();
  rightEye.position.set(0.33, 0.08, 0);
  const rightEyeBall = new THREE.Mesh(eyeGeo, navyMat);
  rightEyeBall.scale.set(1, 1, 0.62);
  const rightGlint = new THREE.Mesh(glintGeo, whiteFlatMat);
  rightGlint.position.set(0.05, 0.055, 0.085);
  rightEye.add(rightEyeBall, rightGlint);
  faceGroup.add(leftEye, rightEye);

  // Rosy oval cheeks
  const cheekGeo = trackGeo(new THREE.SphereGeometry(0.115, 16, 12));
  const leftCheek = new THREE.Mesh(cheekGeo, cheekMat);
  leftCheek.scale.set(1.25, 0.7, 0.28);
  leftCheek.position.set(-0.56, -0.14, 0.01);
  const rightCheek = new THREE.Mesh(cheekGeo, cheekMat);
  rightCheek.scale.set(1.25, 0.7, 0.28);
  rightCheek.position.set(0.56, -0.14, 0.01);
  faceGroup.add(leftCheek, rightCheek);

  // Smile mouth
  const smileCurve = new THREE.QuadraticBezierCurve3(
    new THREE.Vector3(-0.2, -0.12, 0.02),
    new THREE.Vector3(0, -0.32, 0.03),
    new THREE.Vector3(0.2, -0.12, 0.02),
  );
  const smileGeo = trackGeo(new THREE.TubeGeometry(smileCurve, 16, 0.042, 10, false));
  const smileMesh = new THREE.Mesh(smileGeo, navyMat);
  faceGroup.add(smileMesh);

  // Open mouth for drop-ready / needs-review
  const openMouthGeo = trackGeo(new THREE.TorusGeometry(0.09, 0.034, 10, 18));
  const openMouthMesh = new THREE.Mesh(openMouthGeo, navyMat);
  openMouthMesh.position.set(0, -0.2, 0.03);
  openMouthMesh.visible = false;
  faceGroup.add(openMouthMesh);

  // White dog-eared belly document
  const docGroup = new THREE.Group();
  docGroup.position.set(0, -0.45, 0.56);
  bodyPivot.add(docGroup);

  const docGeo = trackGeo(
    new THREE.ExtrudeGeometry(createDocShape(0.64, 0.76, 0.16), {
      depth: 0.06,
      bevelEnabled: true,
      bevelThickness: 0.015,
      bevelSize: 0.015,
      bevelSegments: 2,
    }),
  );
  docGeo.center();
  const mainDoc = new THREE.Mesh(docGeo, whiteMat);
  addOutline(mainDoc, outlineMat, 1.15, 1.13, 1.5);

  const lineLongGeo = trackGeo(new THREE.BoxGeometry(0.38, 0.055, 0.04));
  const lineShortGeo = trackGeo(new THREE.BoxGeometry(0.24, 0.055, 0.04));
  const line1 = new THREE.Mesh(lineLongGeo, navyMat);
  line1.position.set(-0.04, 0.02, 0.05);
  const line2 = new THREE.Mesh(lineShortGeo, navyMat);
  line2.position.set(-0.11, -0.14, 0.05);
  mainDoc.add(line1, line2);
  docGroup.add(mainDoc);

  // Secondary twin doc hidden unless duplicate state triggers
  const twinDoc = new THREE.Mesh(docGeo, whiteMat);
  twinDoc.position.set(0.2, 0.08, -0.05);
  twinDoc.rotation.z = -0.16;
  twinDoc.visible = false;
  addOutline(twinDoc, outlineMat, 1.15, 1.13, 1.5);
  docGroup.add(twinDoc);

  // Curved tube arms akimbo
  const leftArmPivot = new THREE.Group();
  leftArmPivot.position.set(-0.88, -0.1, 0.06);
  const leftArmCurve = new THREE.QuadraticBezierCurve3(
    new THREE.Vector3(0, 0, 0),
    new THREE.Vector3(-0.32, -0.22, 0.04),
    new THREE.Vector3(0.02, -0.48, 0.04),
  );
  const leftArmGeo = trackGeo(new THREE.TubeGeometry(leftArmCurve, 14, 0.052, 10, false));
  leftArmPivot.add(new THREE.Mesh(leftArmGeo, navyMat));
  bodyPivot.add(leftArmPivot);

  const rightArmPivot = new THREE.Group();
  rightArmPivot.position.set(0.88, -0.1, 0.06);
  const rightArmCurve = new THREE.QuadraticBezierCurve3(
    new THREE.Vector3(0, 0, 0),
    new THREE.Vector3(0.32, -0.22, 0.04),
    new THREE.Vector3(-0.02, -0.48, 0.04),
  );
  const rightArmGeo = trackGeo(new THREE.TubeGeometry(rightArmCurve, 14, 0.052, 10, false));
  rightArmPivot.add(new THREE.Mesh(rightArmGeo, navyMat));
  bodyPivot.add(rightArmPivot);

  // L-shaped feet
  const legGeo = trackGeo(new THREE.CylinderGeometry(0.052, 0.052, 0.36, 10));
  const footGeo = trackGeo(new THREE.CapsuleGeometry(0.052, 0.22, 6, 10));

  const leftLegPivot = new THREE.Group();
  leftLegPivot.position.set(-0.4, -0.88, 0.04);
  const leftLeg = new THREE.Mesh(legGeo, navyMat);
  leftLeg.position.set(0, -0.16, 0);
  const leftFoot = new THREE.Mesh(footGeo, navyMat);
  leftFoot.rotation.z = Math.PI / 2;
  leftFoot.position.set(-0.1, -0.34, 0.05);
  leftLegPivot.add(leftLeg, leftFoot);

  const rightLegPivot = new THREE.Group();
  rightLegPivot.position.set(0.4, -0.88, 0.04);
  const rightLeg = new THREE.Mesh(legGeo, navyMat);
  rightLeg.position.set(0, -0.16, 0);
  const rightFoot = new THREE.Mesh(footGeo, navyMat);
  rightFoot.rotation.z = Math.PI / 2;
  rightFoot.position.set(0.1, -0.34, 0.05);
  rightLegPivot.add(rightLeg, rightFoot);

  root.add(leftLegPivot, rightLegPivot);

  let nextBlinkAt = 3.2;

  function update(
    elapsed: number,
    pose: SnappyPose,
    gazeX: number,
    gazeY: number,
    stateAge: number,
    patrolDir: number,
  ) {
    let breath = Math.sin((elapsed * Math.PI * 2) / 3.4) * 0.025;
    let bodyY = -0.05 + breath * 1.1;
    let bodyRotZ = 0;
    let bodyRotX = 0;
    let idleYaw = 0;
    let scaleX = 1 - breath * 0.35;
    let scaleY = 1 + breath;
    const tabsLagY = Math.sin(((elapsed - 0.06) * Math.PI * 2) / 3.4) * 0.02;
    let tabsRotZ = 0;
    let leftArmZ = 0;
    let rightArmZ = 0;
    let leftLegX = 0;
    let rightLegX = 0;
    let docRotX = 0;

    smileMesh.visible = true;
    openMouthMesh.visible = false;
    twinDoc.visible = false;
    leftGlint.visible = true;
    rightGlint.visible = true;

    let blinkScaleY = 1;
    if (elapsed >= nextBlinkAt) {
      const blinkProgress = (elapsed - nextBlinkAt) / 0.14;
      if (blinkProgress < 1) {
        blinkScaleY = Math.max(0.14, Math.abs(blinkProgress * 2 - 1));
      } else {
        nextBlinkAt = elapsed + 3.4 + (Math.sin(elapsed * 12.9898) + 1) * 1.2;
      }
    }

    switch (pose) {
      case "patrol": {
        const stride = elapsed * 10.0;
        bodyY = -0.05 + Math.abs(Math.sin(stride)) * 0.11;
        bodyRotZ = Math.sin(stride) * 0.095;
        leftLegX = Math.sin(stride) * 0.68;
        rightLegX = -Math.sin(stride) * 0.68;
        leftArmZ = -0.18 + Math.sin(stride) * 0.36;
        rightArmZ = 0.18 + Math.sin(stride) * 0.36;
        tabsRotZ = -Math.sin(stride - 0.45) * 0.14;
        break;
      }
      case "sitting": {
        breath = Math.sin((elapsed * Math.PI * 2) / 3.8) * 0.02;
        bodyY = -0.22 + breath;
        scaleY = 0.96 + breath;
        scaleX = 1.03 - breath * 0.3;
        bodyRotZ = Math.sin(elapsed * 0.55) * 0.025;
        leftLegX = -0.95;
        rightLegX = -0.95;
        leftLegPivot.position.y = -0.82;
        rightLegPivot.position.y = -0.82;
        leftArmZ = 0.12;
        rightArmZ = -0.12;
        break;
      }
      case "dragged": {
        bodyY = 0.06;
        bodyRotZ = Math.sin(elapsed * 5.2) * 0.14;
        leftLegX = Math.sin(elapsed * 14) * 0.52;
        rightLegX = -Math.sin(elapsed * 14) * 0.52;
        leftArmZ = -1.2 + Math.sin(elapsed * 12) * 0.18;
        rightArmZ = 1.2 - Math.sin(elapsed * 12) * 0.18;
        tabsRotZ = Math.sin(elapsed * 10) * 0.16;
        smileMesh.visible = false;
        openMouthMesh.visible = true;
        break;
      }
      case "falling": {
        bodyY = 0.08;
        bodyRotZ = Math.sin(elapsed * 11) * 0.1;
        bodyRotX = 0.08;
        scaleY = 1.08;
        scaleX = 0.93;
        leftLegX = Math.sin(elapsed * 22) * 0.72;
        rightLegX = -Math.sin(elapsed * 22) * 0.72;
        leftArmZ = -1.65;
        rightArmZ = 1.65;
        tabsRotZ = Math.sin(elapsed * 18) * 0.22;
        smileMesh.visible = false;
        openMouthMesh.visible = true;
        break;
      }
      case "landing": {
        const t = Math.min(1, stateAge / 0.26);
        const squash = Math.sin(t * Math.PI) * (1 - t * 0.45);
        scaleY = 1 - squash * 0.26;
        scaleX = 1 + squash * 0.24;
        bodyY = -0.05 - squash * 0.18;
        leftArmZ = -0.55 * squash;
        rightArmZ = 0.55 * squash;
        tabsRotZ = Math.sin(t * Math.PI * 2) * 0.16 * (1 - t);
        break;
      }
      case "drop_ready": {
        const pulse = Math.sin(elapsed * 9) * 0.03;
        scaleY = 1.04 + pulse;
        scaleX = 0.97 - pulse * 0.5;
        bodyY = 0.04;
        leftArmZ = -1.45;
        rightArmZ = 1.45;
        smileMesh.visible = false;
        openMouthMesh.visible = true;
        tabsRotZ = Math.sin(elapsed * 10) * 0.08;
        break;
      }
      case "scanning": {
        bodyRotX = 0.08 + Math.sin(elapsed * 7) * 0.04;
        bodyRotZ = Math.sin(elapsed * 5.2) * 0.07;
        docRotX = -0.25 + Math.sin(elapsed * 9) * 0.12;
        tabsRotZ = Math.sin(elapsed * 9 - 0.3) * 0.16;
        leftArmZ = -0.35;
        rightArmZ = 0.35;
        break;
      }
      case "sorted": {
        const hop = Math.max(0, Math.sin(Math.min(stateAge, 0.55) * (Math.PI / 0.55)));
        bodyY = -0.05 + hop * 0.28;
        scaleY = 1 + hop * 0.09;
        scaleX = 1 - hop * 0.07;
        leftArmZ = -1.25 - Math.sin(elapsed * 14) * 0.25;
        rightArmZ = 1.25 + Math.sin(elapsed * 14) * 0.25;
        break;
      }
      case "needs_review": {
        bodyRotZ = 0.13 + Math.sin(elapsed * 2.4) * 0.03;
        tabsRotZ = -0.08;
        smileMesh.visible = false;
        openMouthMesh.visible = true;
        break;
      }
      case "duplicate": {
        twinDoc.visible = true;
        twinDoc.position.x = 0.22 + Math.sin(elapsed * 6) * 0.04;
        bodyRotZ = -0.06 + Math.sin(elapsed * 4) * 0.04;
        docRotX = -0.14;
        break;
      }
      case "sleeping": {
        breath = Math.sin((elapsed * Math.PI * 2) / 4.4) * 0.02;
        bodyY = -0.16;
        scaleY = 0.94 + breath;
        scaleX = 1.04 - breath * 0.4;
        blinkScaleY = 0.16;
        leftGlint.visible = false;
        rightGlint.visible = false;
        leftLegPivot.position.y = -0.78;
        rightLegPivot.position.y = -0.78;
        bodyRotX = 0.08;
        break;
      }
      case "standing":
      default: {
        // Subtle idle look-around when standing calmly
        const glanceWave = Math.sin(elapsed * 0.72);
        if (Math.abs(gazeX) < 0.08 && Math.abs(gazeY) < 0.08) {
          idleYaw = glanceWave * 0.14;
          bodyRotZ = Math.sin(elapsed * 0.48) * 0.025;
        }
        leftLegPivot.position.y = -0.88;
        rightLegPivot.position.y = -0.88;
        break;
      }
    }

    if (pose !== "sleeping" && pose !== "sitting") {
      leftLegPivot.position.y = -0.88;
      rightLegPivot.position.y = -0.88;
    }

    const turnYaw = pose === "patrol" ? (patrolDir >= 0 ? 0.24 : -0.24) : idleYaw;
    bodyPivot.position.y = bodyY;
    bodyPivot.scale.set(scaleX, scaleY, 1);
    bodyPivot.rotation.set(bodyRotX, gazeX * 0.22 + turnYaw, bodyRotZ);

    tabsPivot.position.y = 0.9 + tabsLagY;
    tabsPivot.rotation.z = tabsRotZ;

    leftEye.scale.set(1, blinkScaleY, 1);
    rightEye.scale.set(1, blinkScaleY, 1);
    faceGroup.position.x = gazeX * 0.07 + idleYaw * 0.16;
    faceGroup.position.y = 0.24 - gazeY * 0.04;

    leftArmPivot.rotation.z = leftArmZ;
    rightArmPivot.rotation.z = rightArmZ;
    leftLegPivot.rotation.x = leftLegX;
    rightLegPivot.rotation.x = rightLegX;
    docGroup.rotation.x = docRotX;

    // Ground contact shadow fades when airborne and widens on landing squash
    if (shadowMesh && shadowMat) {
      if (pose === "falling" || pose === "dragged") {
        shadowMat.opacity = 0.0;
      } else if (pose === "landing") {
        shadowMesh.scale.set(1.22, 1.15, 1);
        shadowMat.opacity = 0.85;
      } else {
        const lift = Math.max(0, bodyY + 0.05);
        const s = Math.max(0.66, 1 - lift * 0.72);
        shadowMesh.scale.set(s, s, 1);
        shadowMat.opacity = Math.max(0.32, 0.72 - lift * 0.85);
      }
    }
  }

  function dispose() {
    for (const g of geometries) g.dispose();
    for (const m of materials) m.dispose();
    for (const t of textures) t.dispose();
  }

  return { root, update, dispose };
}
